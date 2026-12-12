use crate::{TOOL, VERSION};
use std::{collections::BTreeMap, fmt::Write, path::Path};
use unicode_width::UnicodeWidthStr;
use wspackager::{Build, archive_stem};

fn paint(text: &str, code: &str, color: bool) -> String {
    if color {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

pub fn header(source: &Path, color: bool) -> String {
    let rows = [
        format!("📦  {TOOL}@{VERSION}"),
        format!("📂  {}", source.display()),
        format!("🌍  {}", env!("CARGO_PKG_REPOSITORY")),
    ];
    let width = rows.iter().map(|s| s.width()).max().unwrap_or(0);
    let border = "─".repeat(width + 2);
    let mut result = format!("╭{border}╮\n");
    for row in rows {
        writeln!(
            result,
            "│ {}{} │",
            paint(&row, "1", color),
            " ".repeat(width - row.width())
        )
        .unwrap();
    }
    format!("{result}╰{border}╯\n\n")
}

#[derive(Default)]
struct Tree<'a>(BTreeMap<&'a str, Tree<'a>>);

impl<'a> Tree<'a> {
    fn render(&self, out: &mut String, prefix: &str, color: bool) {
        for (i, (name, children)) in self.0.iter().enumerate() {
            let last = i + 1 == self.0.len();
            let label = if !children.0.is_empty() {
                paint(name, "1", color)
            } else if archive_stem(name).is_some() {
                paint(name, "1;36", color)
            } else {
                name.to_string()
            };
            writeln!(out, "{prefix}{}── {label}", if last { '└' } else { '├' }).unwrap();
            if !children.0.is_empty() {
                children.render(
                    out,
                    &format!("{prefix}{}", if last { "    " } else { "│   " }),
                    color,
                );
            }
        }
    }
}

fn tree(entries: &[String], color: bool) -> String {
    let mut root = Tree::default();
    for file in entries {
        let mut node = &mut root;
        for part in file.split('/') {
            node = node.0.entry(part).or_default();
        }
    }
    let mut output = String::new();
    root.render(&mut output, "", color);
    output
}

pub fn summary(build: &Build, color: bool) -> String {
    format!(
        "{}\n{}-> {} ({})\n",
        paint(&build.result.filename, "1;32", color),
        tree(&build.entries, color),
        paint("Package generated", "1;32", color),
        build.result.filesize
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_formatting() {
        assert_eq!(tree(&[], false), "");
        assert_eq!(
            tree(
                &[
                    "z.txt".into(),
                    "dir/file.txt".into(),
                    "archive.tar.gz".into(),
                    "a.txt".into()
                ],
                true
            ),
            "├── a.txt\n├── \x1b[1;36marchive.tar.gz\x1b[0m\n├── \x1b[1mdir\x1b[0m\n│   └── file.txt\n└── z.txt\n"
        );
    }
}
