use crate::{
    Build, Error, Result, RunResult,
    archive::{Archive, Content},
    archive_stem,
    manifest::{Input, Manifest},
    source::{self, Source, normalize},
};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Plan {
    direct: IndexSet<String>,
    generate: Vec<Input>,
    intermediate: HashSet<String>,
}

#[derive(Serialize)]
struct Ambiguous<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    file: String,
    roots: Vec<&'a String>,
}

fn missing_error(missing: Vec<String>, ambiguous: Vec<Ambiguous<'_>>) -> Error {
    let mut lines = Vec::new();
    if !missing.is_empty() {
        lines.push("The following files could not be found:".to_owned());
        lines.extend(missing.iter().map(|name| format!("- {name}")));
    }
    if !ambiguous.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push("The following files matched multiple prepack source directories:".to_owned());
        for item in &ambiguous {
            let roots = item.roots.iter().map(|s| s.as_str()).collect::<Vec<_>>();
            lines.push(format!("- {} (matched: {})", item.file, roots.join(", ")));
        }
    }
    Error::file(
        if ambiguous.is_empty() {
            "REQUIRED_FILES_MISSING"
        } else {
            "REQUIRED_FILES_AMBIGUOUS"
        },
        lines.join("\n"),
        json!({"files": missing, "ambiguous": ambiguous}),
    )
}

fn stem(name: &str) -> &str {
    archive_stem(name).unwrap_or(name)
}

impl Plan {
    fn resolve(source: &Source, inputs: Vec<Input>) -> Result<Self> {
        let mut unique = IndexMap::<String, Input>::new();
        for mut input in inputs {
            if let Some(old) = unique.get(&input.path) {
                input.style |= old.style;
                input.intermediate &= old.intermediate;
            }
            unique.insert(input.path.clone(), input);
        }
        let mut plan = Plan::default();
        let mut direct = IndexSet::from(["package.xml".to_owned()]);
        let mut roots = IndexSet::new();
        for (path, input) in unique {
            if input.intermediate {
                plan.intermediate.insert(path.clone());
            }
            if source::has_magic(&path) {
                let found = source.matches(&path)?;
                if found.is_empty() {
                    return Err(missing_error(vec![path], Vec::new()));
                }
                direct.extend(found);
            } else if input.style
                || ((input.dependency.is_some() || archive_stem(&path).is_some())
                    && source.stat(&path)?.is_none())
            {
                let dir = normalize(stem(&path))?;
                if input.dependency.is_none() {
                    roots.insert(dir);
                }
                plan.generate.push(input);
            } else {
                direct.insert(path);
            }
        }
        plan.generate.sort_by_key(|input| !input.intermediate);
        let mut missing = Vec::new();
        let mut ambiguous = Vec::new();
        for file in direct {
            if let Some(meta) = source.stat(&file)? {
                if meta.is_dir() {
                    return Err(Error::file(
                        "REQUIRED_FILE_INVALID",
                        format!("Required file '{file}' is a directory."),
                        json!({"file": file}),
                    ));
                }
                if !meta.is_file() {
                    return Err(source::unsupported(&file));
                }
                plan.direct.insert(file);
                continue;
            }
            let mut candidates = Vec::new();
            for root in &roots {
                if source
                    .stat(&format!("{root}/{file}"))?
                    .is_some_and(|m| m.is_file())
                {
                    candidates.push(root);
                }
            }
            match candidates.len() {
                0 => missing.push(file),
                1 => {}
                _ => ambiguous.push(Ambiguous {
                    kind: "ambiguous",
                    file,
                    roots: candidates,
                }),
            }
        }
        if !missing.is_empty() || !ambiguous.is_empty() {
            return Err(missing_error(missing, ambiguous));
        }
        Ok(plan)
    }

    fn validate_destination(&self, source: &Source, destination: &Path) -> Result<()> {
        let paths = self.direct.iter().map(String::as_str).chain(
            self.generate
                .iter()
                .flat_map(|item| [item.path.as_str(), stem(&item.path)]),
        );
        for file in paths {
            check_conflict(destination, &source.root.join(file), file)?;
        }
        Ok(())
    }
}

fn check_conflict(destination: &Path, input: &Path, label: &str) -> Result<()> {
    #[cfg(windows)]
    let overlaps = PathBuf::from(destination.to_string_lossy().to_lowercase())
        .starts_with(input.to_string_lossy().to_lowercase());
    #[cfg(not(windows))]
    let overlaps = destination.starts_with(input);
    if overlaps {
        return Err(Error::file(
            "DESTINATION_CONFLICT",
            format!("Destination conflicts with package source '{label}'."),
            json!({"destination":destination,"source":label}),
        ));
    }
    Ok(())
}

fn canonical_output(path: &Path) -> Result<PathBuf> {
    let mut parts = Vec::new();
    let mut cursor = path;
    loop {
        match dunce::canonicalize(cursor) {
            Ok(mut parent) => {
                for part in parts.into_iter().rev() {
                    parent.push(part);
                }
                return Ok(parent);
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::NotFound && cursor.file_name().is_some() =>
            {
                parts.push(cursor.file_name().unwrap());
                cursor = cursor.parent().unwrap();
            }
            Err(err) => return Err(err.into()),
        }
    }
}

fn find_package(source: &Source, dir: &str, identifier: &str) -> Result<PathBuf> {
    if source.stat(dir)?.is_some() {
        return Ok(source.root.join(dir));
    }
    let parent = Path::new(dir).parent().unwrap_or(Path::new(""));
    let search = source.root.join(parent);
    let mut first_error = None;
    if parent.as_os_str().is_empty()
        || source
            .stat(&parent.to_string_lossy())?
            .is_some_and(|m| m.is_dir())
    {
        let root = Source::new(search.clone());
        for file in root.matches("**/package.xml")? {
            let candidate = Source::new(search.join(file).parent().unwrap().to_owned());
            match Manifest::read(&candidate) {
                Ok(manifest) if manifest.name == identifier => return Ok(candidate.root),
                Err(err) if first_error.is_none() => first_error = Some(err),
                _ => {}
            }
        }
    }
    Err(first_error.unwrap_or_else(|| {
        Error::new(
            "PackageLookupError",
            "INCLUDED_PACKAGE_NOT_FOUND",
            format!("Unable to locate package '{identifier}', which is defined to be included"),
            json!({"identifier": identifier, "searchRoot": search}),
        )
    }))
}

struct Context {
    destination: PathBuf,
    ancestors: Vec<PathBuf>,
    stale: IndexSet<PathBuf>,
}

impl Context {
    fn assemble(
        &mut self,
        source: Source,
        manifest: Manifest,
        pips: &BTreeMap<String, String>,
    ) -> Result<Archive> {
        if self.ancestors.contains(&source.root) {
            return Err(Error::file(
                "PACKAGE_CYCLE",
                "Included packages contain a circular dependency.",
                json!({"source": source.root, "ancestors": self.ancestors}),
            ));
        }
        if self.ancestors.len() >= 64 {
            return Err(Error::file(
                "PACKAGE_DEPTH",
                "Included packages exceed the nesting limit.",
                json!({"source": source.root}),
            ));
        }
        self.ancestors.push(source.root.clone());
        let plan = Plan::resolve(&source, manifest.inputs(&source, pips)?)?;
        plan.validate_destination(&source, &self.destination)?;
        let mut archive = Archive::default();
        let excluded = plan
            .intermediate
            .iter()
            .map(|path| stem(path).to_owned())
            .collect();
        let mut overlays = BTreeMap::new();
        for file in &plan.direct {
            if !plan.intermediate.contains(file) {
                archive.add(file, Content::Disk(source.root.join(file)));
            }
        }
        for item in plan.generate {
            let path = &item.path;
            let dir = stem(path);
            let nested = if let Some(identifier) = &item.dependency {
                let root = find_package(&source, dir, identifier)?;
                check_conflict(&self.destination, &root, dir)?;
                let child = Source::new(root);
                let manifest = Manifest::read(&child)?;
                self.assemble(child, manifest, &BTreeMap::new())?
            } else {
                let meta = source.stat(dir)?;
                if !meta.as_ref().is_some_and(|m| m.is_dir()) {
                    let (code, reason) = if meta.is_none() {
                        (
                            "PREPACK_SOURCE_MISSING",
                            format!("source directory '{dir}' could not be found"),
                        )
                    } else {
                        (
                            "PREPACK_SOURCE_INVALID",
                            format!("source path '{dir}' is not a directory"),
                        )
                    };
                    return Err(Error::file(
                        code,
                        format!("Unable to prepack '{path}': {reason}"),
                        json!({"sourcePath": dir, "archivePath": path}),
                    ));
                }
                if item.style && source.stat(path)?.is_some() {
                    self.stale.insert(source.root.join(path));
                }
                Archive::directory(&source, dir, &excluded, &mut overlays)?
            };
            let file = nested.nested(path)?;
            if item.intermediate {
                overlays.insert(path.clone(), file);
            } else {
                archive.add(path, Content::Generated(file));
            }
        }
        self.ancestors.pop();
        Ok(archive)
    }
}

fn size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 Byte".into();
    }
    let mut amount = bytes as f64;
    let mut unit = "Bytes";
    for next in ["KB", "MB", "GB", "TB"] {
        if amount < 1000.0 {
            break;
        }
        amount /= 1000.0;
        unit = next;
    }
    format!("{} {unit}", amount.round())
}

pub fn build(root: &Path, destination: &Path, pips: &BTreeMap<String, String>) -> Result<Build> {
    let source = Source::new(dunce::canonicalize(root)?);
    let manifest = Manifest::read(&source)?;
    let mut output = destination.to_owned();
    if archive_stem(&output.to_string_lossy()).is_none() {
        output.push("{name}_v{version}.tar.gz");
    }
    let version = manifest
        .version
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    let output = PathBuf::from(
        output
            .to_string_lossy()
            .replacen("{name}", &manifest.name, 1)
            .replacen("{version}", &version, 1),
    );
    let mut context = Context {
        destination: canonical_output(&output)?,
        ancestors: Vec::new(),
        stale: IndexSet::new(),
    };
    let archive = context.assemble(source, manifest, pips)?;
    let entries = archive.files();
    let bytes = archive.publish(&output, &context.stale.into_iter().collect::<Vec<_>>())?;
    let result = RunResult {
        filename: output.file_name().unwrap().to_string_lossy().into_owned(),
        path: output,
        filesize: size(bytes),
    };
    Ok(Build { result, entries })
}
