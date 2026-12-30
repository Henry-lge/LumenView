//! The plans between two starts, by account.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::{Paused, Plan, Progress};

pub(crate) type Plans = BTreeMap<String, Vec<Plan>>;

pub(crate) struct File(Option<PathBuf>);

impl File {
    /// `None`: memory only. A damaged file is set aside: the server keeps the
    /// stops of every position, only the plans are lost. Then the last value is
    /// `true`, so that the user hears of it.
    pub fn open(dir: Option<&Path>) -> io::Result<(Self, Plans, bool)> {
        let Some(path) = dir.map(|d| d.join("plans.json")) else { return Ok((Self(None), Plans::new(), false)) };
        let mut damaged = false;
        let mut plans: Plans = match fs::read(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Plans::new(),
            Err(e) => return Err(e),
            Ok(raw) => match serde_json::from_slice(&raw) {
                Ok(plans) => plans,
                Err(e) => {
                    let aside = path.with_extension("damaged.json");
                    println!("Plans for trailing stops cannot be read ({e}), put aside as {}", aside.display());
                    fs::rename(&path, aside)?;
                    damaged = true;
                    Plans::new()
                }
            },
        };
        // Nobody looks any more for what was on its way when the program ended.
        for plan in plans.values_mut().flatten() {
            if plan.progress.iter().any(|p| matches!(p, Progress::Sending { .. })) {
                plan.paused = Some(Paused::Unclear);
            }
        }
        Ok((Self(Some(path)), plans, damaged))
    }

    /// On disk when it returns.
    pub fn write(&self, plans: &Plans) -> io::Result<()> {
        let Some(path) = &self.0 else { return Ok(()) };
        let new = path.with_extension("json.tmp");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec(plans)?)?;
        file.sync_all()?;
        fs::rename(new, path)
    }
}
