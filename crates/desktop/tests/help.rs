//! Only a real start moves the settings of the program's old name.
#![cfg(target_os = "linux")]

use std::fs;
use std::process::Command;

#[test]
fn help_moves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("tradingui");
    fs::create_dir(&old).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_lumenview-desktop"));
    let done = program.arg("--help").env("XDG_CONFIG_HOME", dir.path()).output().unwrap();
    assert!(done.status.success());
    assert!(old.symlink_metadata().unwrap().is_dir());
    assert_eq!((fs::read_dir(&old).unwrap().count(), fs::read_dir(dir.path()).unwrap().count()), (0, 1));
}
