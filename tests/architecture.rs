#![expect(clippy::unwrap_used, reason = "test code: a panic is a test failure")]

use std::fs;
use std::path::{Path, PathBuf};

const ALLOWED_IMPORTS_BY_MODULE: &[(&str, &[&str])] = &[
	("agent", &[]),
	("config", &[]),
	("platform", &["agent"]),
	("shells", &["platform"]),
	("store", &["agent", "platform"]),
	("runner", &["agent"]),
	("providers", &["agent", "config"]),
	("ui", &["agent"]),
	("runtime", &["agent", "providers", "runner", "store", "ui"]),
	(
		"cli",
		&["agent", "config", "platform", "providers", "runner", "runtime", "shells", "store", "ui"],
	),
];

#[test]
fn modules_import_only_what_their_layer_allows() {
	let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
	let mut violations = Vec::new();

	for entry in fs::read_dir(&src).unwrap() {
		let path = entry.unwrap().path();
		let Some(module) = path.file_name().and_then(|name| name.to_str()) else { continue };

		if !path.is_dir() {
			continue;
		}

		let Some((_, allowed)) = ALLOWED_IMPORTS_BY_MODULE.iter().find(|(name, _)| *name == module)
		else {
			violations.push(format!("src/{module} has no entry in ALLOWED_IMPORTS_BY_MODULE"));
			continue;
		};

		for file in rust_files(&path) {
			let source = fs::read_to_string(&file).unwrap();

			for imported in imported_modules(&source) {
				if imported != module && !allowed.contains(&imported) {
					violations.push(format!("{} imports crate::{imported}", file.display()));
				}
			}
		}
	}

	assert!(violations.is_empty(), "{}", violations.join("\n"));
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
	let mut files = Vec::new();

	for entry in fs::read_dir(dir).unwrap() {
		let path = entry.unwrap().path();

		if path.is_dir() {
			files.extend(rust_files(&path));
		} else if path.extension().is_some_and(|extension| extension == "rs") {
			files.push(path);
		}
	}

	files
}

fn imported_modules(source: &str) -> Vec<&str> {
	source
		.split("crate::")
		.skip(1)
		.flat_map(|after| match after.strip_prefix('{') {
			Some(group) => top_level_entries(group),
			None => vec![after],
		})
		.map(leading_name)
		.filter(|name| is_module_name(name))
		.collect()
}

fn is_module_name(name: &str) -> bool {
	name.starts_with(|c: char| c.is_ascii_lowercase())
}

fn top_level_entries(group: &str) -> Vec<&str> {
	let mut entries = Vec::new();
	let mut depth = 0_usize;
	let mut entry_start = 0;

	for (index, c) in group.char_indices() {
		match c {
			'{' => depth += 1,
			'}' if depth == 0 => {
				entries.extend(group.get(entry_start..index));
				break;
			}
			'}' => depth -= 1,
			',' if depth == 0 => {
				entries.extend(group.get(entry_start..index));
				entry_start = index + 1;
			}
			_ => {}
		}
	}

	entries
}

fn leading_name(path: &str) -> &str {
	let path = path.trim_start();
	let end = path.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(path.len());

	path.get(..end).unwrap_or_default()
}
