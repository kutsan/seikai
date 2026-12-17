#![expect(clippy::unwrap_used, reason = "test code: a panic is a test failure")]

use std::fs;
use std::path::{Path, PathBuf};

use unicode_width::UnicodeWidthChar as _;

#[test]
fn the_interface_uses_no_ambiguous_width_characters() {
	let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
	let mut found = Vec::new();

	for file in rust_files(&ui) {
		let source = fs::read_to_string(&file).unwrap();

		for (index, line) in source.lines().enumerate() {
			for character in line.chars() {
				if character.width() != character.width_cjk() {
					found.push(format!("{}:{}: {character}", file.display(), index + 1));
				}
			}
		}
	}

	assert!(found.is_empty(), "{}", found.join("\n"));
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
