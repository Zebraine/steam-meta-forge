use std::{
    fs::{self, File},
    io::{self, Read},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    thread,
};

use crate::{VdfError, VdfMap};

use super::{
    AppEntryInfo, Shard, ShardHeader,
    layout::{HEADER_SIZE, read_index},
    shard_filename, shard_index_for_app,
};

#[derive(Debug, Clone)]
pub struct V42Store {
    dir: PathBuf,
}

impl V42Store {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, VdfError> {
        let dir = dir.as_ref();
        if !fs::metadata(dir)?.is_dir() {
            return Err(
                io::Error::new(io::ErrorKind::NotADirectory, dir.display().to_string()).into(),
            );
        }
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    pub fn shard_path(&self, shard: u8) -> PathBuf {
        self.dir.join(shard_filename(shard))
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn load_shard(&self, shard: u8) -> Result<Shard, VdfError> {
        let loaded = Shard::from_bytes(&fs::read(self.shard_path(shard))?)?;
        loaded.header().check_shard(shard)?;
        Ok(loaded)
    }

    pub fn load_shard_for_app(&self, appid: u32) -> Result<Shard, VdfError> {
        self.load_shard(shard_index_for_app(appid))
    }

    pub fn load_app(&self, appid: u32) -> Result<Option<(AppEntryInfo, VdfMap)>, VdfError> {
        let shard = self.load_shard_for_app(appid)?;
        let Some(entry) = shard.app(appid) else {
            return Ok(None);
        };
        Ok(Some((
            entry.info(),
            entry.decode(shard.string_table())?.into_owned(),
        )))
    }

    pub fn list_shards_present(&self) -> Vec<u8> {
        (0..=u8::MAX)
            .filter(|&i| self.shard_path(i).is_file())
            .collect()
    }

    pub(crate) fn for_each_in_range(
        &self,
        indices: RangeInclusive<u8>,
        mut visit: impl FnMut(AppEntryInfo, u8, VdfMap) -> Result<(), VdfError>,
    ) -> Result<(), VdfError> {
        for index in indices {
            let shard = match self.load_shard(index) {
                Err(VdfError::Io(err)) if err.kind() == io::ErrorKind::NotFound => continue,
                result => result?,
            };
            for entry in shard.entries() {
                let map = entry.decode(shard.string_table())?.into_owned();
                visit(entry.info(), index, map)?;
            }
        }
        Ok(())
    }

    pub fn map_apps_parallel<T, F>(&self, map_app: F) -> Result<Vec<T>, VdfError>
    where
        T: Send,
        F: Fn(AppEntryInfo, u8, VdfMap) -> Result<T, VdfError> + Sync,
    {
        let workers = thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, 8);
        let scan = |indices| -> Result<_, VdfError> {
            let mut apps = Vec::new();
            self.for_each_in_range(indices, |info, index, map| {
                apps.push(map_app(info, index, map)?);
                Ok(())
            })?;
            Ok(apps)
        };
        if workers == 1 {
            return scan(0..=u8::MAX);
        }

        thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for i in 0..workers {
                let first = (i * 256 / workers) as u8;
                let last = ((i + 1) * 256 / workers - 1) as u8;
                let handle =
                    thread::Builder::new().spawn_scoped(scope, move || scan(first..=last))?;
                handles.push(handle);
            }

            // Join in shard order so both the output and the first error match a serial scan.
            let mut batches = Vec::with_capacity(workers);
            for handle in handles {
                let batch = handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                batches.push(batch);
            }
            let mut apps = Vec::with_capacity(batches.iter().map(Vec::len).sum());
            for batch in batches {
                apps.extend(batch);
            }
            Ok(apps)
        })
    }

    // The catalog fast path reads only the header and the index. Full CRC and
    // payload checks run in load_shard, where the other sections are available.
    pub fn list_app_ids(&self) -> Result<Vec<u32>, VdfError> {
        let mut ids = Vec::new();
        let mut index = Vec::new();
        for shard in 0..=u8::MAX {
            let mut file = match File::open(self.shard_path(shard)) {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            };
            let mut bytes = [0; HEADER_SIZE];
            file.read_exact(&mut bytes)?;
            let header = ShardHeader::read(&bytes, file.metadata()?.len())?;
            header.check_shard(shard)?;
            index.clear();
            file.take(u64::from(header.index_size))
                .read_to_end(&mut index)?;
            if index.len() != header.index_size as usize {
                return Err(VdfError::Truncated);
            }
            ids.extend(
                read_index(&index, &header)?
                    .into_iter()
                    .map(|entry| entry.appid),
            );
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }
}
