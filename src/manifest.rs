use crate::{
    Error, Result, archive_stem,
    source::{self, Source, normalize},
};
use roxmltree::{Document, Node};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Read, path::PathBuf};

pub struct Manifest {
    pub name: String,
    pub version: String,
    instructions: Vec<(String, Option<String>)>,
    dependencies: Vec<Input>,
}

#[derive(Default)]
pub struct Input {
    pub path: String,
    pub dependency: Option<String>,
    pub style: bool,
    pub intermediate: bool,
}

struct Xml {
    kind: &'static str,
    file: PathBuf,
    text: String,
}

impl Xml {
    fn read(source: &Source, relative: &str, kind: &'static str) -> Result<Self> {
        const MAX: u64 = 16 * 1024 * 1024;
        let file = source.root.join(relative);
        let read_error = || {
            Error::file(
                &format!("{}_XML_READ_ERROR", kind.to_uppercase()),
                format!("The {kind}.xml could not be read."),
                json!({"file": file}),
            )
        };
        let Some(meta) = source.stat(relative)? else {
            if kind == "package" {
                return Err(Error::file(
                    "PACKAGE_XML_INACCESSIBLE",
                    "The package.xml could not be accessed in this folder.",
                    json!({"source": source.root}),
                ));
            }
            return Err(read_error());
        };
        if !meta.is_file() {
            return Err(read_error());
        }
        let mut bytes = Vec::new();
        if meta.len() <= MAX {
            source::open_file(&file)
                .map_err(|_| read_error())?
                .take(MAX + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| read_error())?;
        }
        if meta.len() > MAX || bytes.len() as u64 > MAX {
            return Err(Error::new(
                "InvalidXmlError",
                format!("{}_XML_TOO_LARGE", kind.to_uppercase()),
                format!("The {kind}.xml exceeds the 16 MB size limit."),
                json!({"file": file}),
            ));
        }
        let text = String::from_utf8(bytes).map_err(|_| Self::invalid(kind, &file))?;
        Ok(Self { kind, file, text })
    }

    fn invalid(kind: &str, file: &std::path::Path) -> Error {
        Error::new(
            "InvalidXmlError",
            format!("{}_XML_INVALID", kind.to_uppercase()),
            format!("The {kind}.xml does not appear to be a valid XML document."),
            json!({"file": file}),
        )
    }

    fn document(&self) -> Result<Document<'_>> {
        Document::parse(&self.text).map_err(|err| {
            let mut error = Self::invalid(self.kind, &self.file);
            error.meta["line"] = json!(err.pos().row);
            error.meta["column"] = json!(err.pos().col);
            error.meta["reason"] = json!(err.to_string());
            error
        })
    }

    fn structure(&self, field: &str) -> Error {
        Error::new(
            "InvalidXmlError",
            format!("{}_XML_STRUCTURE_INVALID", self.kind.to_uppercase()),
            format!(
                "The {}.xml is missing or has an invalid '{field}' value.",
                self.kind
            ),
            json!({"file": self.file, "field":field}),
        )
    }

    fn required(&self, value: Option<&str>, field: &str) -> Result<String> {
        value
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .ok_or_else(|| self.structure(field))
    }
}

fn children<'a, 'input>(
    node: Node<'a, 'input>,
    tag: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(move |n| n.has_tag_name(tag))
}

fn text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Manifest {
    pub fn read(source: &Source) -> Result<Self> {
        let xml = Xml::read(source, "package.xml", "package")?;
        let doc = xml.document()?;
        let root = doc.root_element();
        if !root.has_tag_name("package") {
            return Err(xml.structure("package"));
        }
        let name = xml.required(root.attribute("name"), "package/@name")?;
        let field = |section: &str, key: &str| {
            let group = children(root, section)
                .next()
                .ok_or_else(|| xml.structure(&format!("package/{section}")))?;
            let value = children(group, key).next().map(text);
            xml.required(value.as_deref(), &format!("package/{section}[0]/{key}"))
        };
        field("authorinformation", "author")?;
        let version = field("packageinformation", "version")?;
        for (value, key) in [
            (&name, "package/@name"),
            (&version, "package/packageinformation[0]/version"),
        ] {
            if value.contains(['/', '\\', ':'])
                || value.bytes().any(|b| b.is_ascii_control())
                || matches!(value.as_str(), "." | "..")
            {
                return Err(xml.structure(key));
            }
        }
        let mut instructions = Vec::new();
        for (i, group) in children(root, "instructions").enumerate() {
            if children(group, "void").next().is_some() {
                continue;
            }
            for (j, item) in children(group, "instruction").enumerate() {
                let pip = xml.required(
                    item.attribute("type"),
                    &format!("package/instructions[{i}]/instruction[{j}]/@type"),
                )?;
                let value = text(item);
                let path = if value.is_empty() {
                    None
                } else {
                    Some(normalize(&value)?)
                };
                instructions.push((pip, path));
            }
        }
        let mut dependencies = Vec::new();
        for tag in ["optionalpackage", "requiredpackage"] {
            let section = format!("{tag}s");
            for (i, group) in children(root, &section).enumerate() {
                for (j, item) in children(group, tag).enumerate() {
                    let Some(file) = item
                        .attribute("file")
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                    else {
                        continue;
                    };
                    let dependency = xml.required(
                        Some(&text(item)),
                        &format!("package/{section}[{i}]/{tag}[{j}]"),
                    )?;
                    dependencies.push(Input {
                        path: normalize(file)?,
                        dependency: Some(dependency),
                        ..Input::default()
                    });
                }
            }
        }
        Ok(Self {
            name,
            version,
            instructions,
            dependencies,
        })
    }

    pub fn inputs(self, source: &Source, pips: &BTreeMap<String, String>) -> Result<Vec<Input>> {
        let mut inputs = Vec::new();
        for (pip, path) in self.instructions {
            let path = match path {
                Some(path) => path,
                None => default_pip(source, &pip, pips)?,
            };
            let mut style = false;
            if pip == "style" {
                let dir = archive_stem(&path).unwrap_or(&path);
                if source.stat(dir)?.is_some_and(|m| m.is_dir()) || source.stat(&path)?.is_none() {
                    style_files(source, dir, &mut inputs)?;
                    style = dir != path;
                }
            }
            inputs.push(Input {
                path,
                style,
                ..Input::default()
            });
        }
        inputs.extend(self.dependencies);
        Ok(inputs)
    }
}

fn default_pip(source: &Source, pip: &str, custom: &BTreeMap<String, String>) -> Result<String> {
    if let Some(path) = custom.get(pip).filter(|s| !s.is_empty()) {
        return normalize(path);
    }
    let file = match pip {
        "acpTemplate" => "acptemplates.tar",
        "file" => "files.tar",
        "language" => "language/*.xml",
        "sql" => "install.sql",
        "template" => "templates.tar",
        _ => {
            let candidate = normalize(&format!("{pip}.xml"))?;
            if source.stat(&candidate)?.is_some_and(|m| m.is_file()) {
                return Ok(candidate);
            }
            return Err(Error {
                name: "Error",
                message: format!(
                    "No file was found with the default filename and no filename was provided for the PIP \"{pip}\""
                ),
                code: None,
                meta: Value::Null,
            });
        }
    };
    Ok(file.into())
}

fn style_files(source: &Source, dir: &str, inputs: &mut Vec<Input>) -> Result<()> {
    let xml = Xml::read(source, &format!("{dir}/style.xml"), "style")?;
    let doc = xml.document()?;
    let root = doc.root_element();
    if !root.has_tag_name("style") {
        return Err(xml.structure("style"));
    }
    if let Some(files) = children(root, "files").next() {
        if !files.children().any(|n| n.is_element()) {
            return Err(xml.structure("style/files[0]"));
        }
        for tag in ["templates", "images"] {
            if let Some(node) = children(files, tag).next() {
                let path = xml.required(Some(&text(node)), &format!("style/files[0]/{tag}"))?;
                inputs.push(Input {
                    path: format!("{dir}/{}", normalize(&path)?),
                    intermediate: true,
                    ..Input::default()
                });
            }
        }
    }
    Ok(())
}
