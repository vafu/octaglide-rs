//! File-backed persisted state for the simulator.

use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
};

use crate::runtime::{SLOT_SIZE, StateStore};

#[derive(Debug)]
pub struct FileStateStore {
    path: PathBuf,
}

impl FileStateStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl StateStore for FileStateStore {
    fn read(&self, slot: u8, out: &mut [u8]) -> Option<usize> {
        let mut file = File::open(&self.path).ok()?;
        file.seek(SeekFrom::Start(slot as u64 * SLOT_SIZE as u64))
            .ok()?;
        let read = file.read(out).ok()?;
        (read > 0).then_some(read)
    }

    fn write(&self, slot: u8, data: &[u8]) -> bool {
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&self.path)
        else {
            return false;
        };
        if file
            .seek(SeekFrom::Start(slot as u64 * SLOT_SIZE as u64))
            .is_err()
        {
            return false;
        }
        if file.write_all(data).is_err() {
            return false;
        }
        file.sync_all().is_ok()
    }
}
