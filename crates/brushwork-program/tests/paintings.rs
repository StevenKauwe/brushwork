use std::{fs, io::ErrorKind, path::Path};

use brushwork_program::{Program, render};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replay {
    target: String,
    rgb_sha256: String,
    brushstrokes: usize,
    width: usize,
    height: usize,
}

#[test]
fn checked_in_paintings_replay() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/paintings");
    let entries = match fs::read_dir(root) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let dir = entry?.path();
        if !dir.is_dir() {
            continue;
        }
        let source = dir.join("program.json");
        if !source.try_exists()? {
            continue;
        }
        let program = Program::from_json(&fs::read_to_string(&source)?).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
        let rendered = render(&program)?;
        let replay_file = dir.join("replay.json");
        let replay: Replay = serde_json::from_str(&fs::read_to_string(&replay_file).unwrap_or_else(|e| panic!("{}: {e}", replay_file.display())))?;
        assert_eq!((rendered.brushstrokes, rendered.width, rendered.height), (replay.brushstrokes, replay.width, replay.height), "{}", source.display());
        if replay.target == env!("TARGET") {
            assert_eq!(format!("{:x}", Sha256::digest(&rendered.rgb)), replay.rgb_sha256, "{}", source.display());
        } else {
            assert_eq!(rendered.rgb, render(&program)?.rgb, "{}", source.display());
        }
    }
    Ok(())
}
