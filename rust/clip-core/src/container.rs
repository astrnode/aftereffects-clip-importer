use anyhow::{Context, Result, anyhow, ensure};
use flate2::{Decompress, FlushDecompress, Status};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    ops::Range,
    path::Path,
    sync::Mutex,
};

pub(crate) fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N]> {
    bytes
        .get(offset..)
        .and_then(|rest| rest.first_chunk::<N>())
        .copied()
        .ok_or_else(|| anyhow!("Truncated CLIP data at byte {offset}."))
}

pub(crate) fn be32(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(field(bytes, offset)?))
}

pub(crate) fn le32(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(field(bytes, offset)?))
}

pub(crate) fn inflate(bytes: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut decoded = vec![0; expected.checked_add(1).context("CLIP data too large.")?];
    let mut inflater = Decompress::new(true);
    let status = inflater.decompress(bytes, &mut decoded, FlushDecompress::Finish)?;
    ensure!(
        status == Status::StreamEnd
            && inflater.total_out() == expected as u64
            && inflater.total_in() == bytes.len() as u64,
        "The zlib stream does not match its declared size."
    );
    decoded.truncate(expected);
    Ok(decoded)
}

pub(crate) struct Container {
    file: Mutex<File>,
    database: Range<u64>,
    external: HashMap<Vec<u8>, Range<u64>>,
}

impl Container {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
        let size = file.metadata()?.len();
        let mut header = [0; 24];
        file.read_exact(&mut header).context("Read CLIP header")?;
        ensure!(
            &header[..8] == b"CSFCHUNK" && size >= 80,
            "This is not a Clip Studio Paint document."
        );
        ensure!(
            u64::from_be_bytes(field(&header, 8)?) == size
                && u64::from_be_bytes(field(&header, 16)?) == 24,
            "Invalid CLIP container length."
        );
        let mut external = HashMap::new();
        let mut database = None;
        let mut position = 24_u64;
        while position.saturating_add(16) <= size {
            file.seek(SeekFrom::Start(position))?;
            let mut header = [0; 16];
            file.read_exact(&mut header)?;
            let length = u64::from_be_bytes(field(&header, 8)?);
            let start = position + 16;
            let end = start
                .checked_add(length)
                .filter(|end| *end <= size)
                .context("Invalid CLIP chunk length.")?;
            match &header[..8] {
                b"CHNKExta" => {
                    ensure!(length >= 16, "Truncated CLIP external chunk.");
                    let mut number = [0; 8];
                    file.read_exact(&mut number)?;
                    let id_size = u64::from_be_bytes(number);
                    ensure!(
                        (1..=128).contains(&id_size) && 16 + id_size <= length,
                        "Invalid CLIP external chunk ID."
                    );
                    let mut id = vec![0; id_size as usize];
                    file.read_exact(&mut id)?;
                    file.read_exact(&mut number)?;
                    ensure!(
                        u64::from_be_bytes(number) == length - 16 - id_size,
                        "Invalid CLIP external chunk body."
                    );
                    ensure!(
                        external.insert(id, start + 16 + id_size..end).is_none(),
                        "Duplicate external chunk ID."
                    );
                }
                b"CHNKSQLi" => {
                    ensure!(
                        database.is_none() && (16..=268_435_456).contains(&length),
                        "Invalid CLIP database size."
                    );
                    let mut magic = [0; 16];
                    file.read_exact(&mut magic)?;
                    ensure!(
                        &magic == b"SQLite format 3\0",
                        "Invalid CLIP database header."
                    );
                    database = Some(start..end);
                }
                b"CHNKFoot" => {
                    ensure!(length == 0 && end == size, "Invalid CLIP footer.");
                    return Ok(Self {
                        file: Mutex::new(file),
                        database: database.context("The CLIP database is missing.")?,
                        external,
                    });
                }
                _ => {}
            }
            position = end;
        }
        Err(anyhow!("The CLIP footer is missing."))
    }

    fn read(&self, range: &Range<u64>, limit: usize) -> Result<Vec<u8>> {
        let count = usize::try_from(range.end - range.start)?;
        ensure!(count <= limit, "CLIP data exceeds the supported size.");
        let mut file = self
            .file
            .lock()
            .map_err(|_| anyhow!("The CLIP reader is unavailable."))?;
        file.seek(SeekFrom::Start(range.start))?;
        let mut output = vec![0; count];
        file.read_exact(&mut output)?;
        Ok(output)
    }

    pub(crate) fn contains(&self, id: &[u8]) -> bool {
        self.external.contains_key(id)
    }

    pub(crate) fn external(&self, id: &[u8], limit: usize) -> Result<Option<Vec<u8>>> {
        self.external
            .get(id)
            .map(|range| self.read(range, limit))
            .transpose()
    }

    pub(crate) fn with_database<T>(
        &self,
        read: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        let mut file = tempfile::NamedTempFile::new()?;
        file.write_all(&self.read(&self.database, 256 * 1024 * 1024)?)?;
        file.flush()?;
        let db = Connection::open_with_flags(file.path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA query_only = ON;")?;
        read(&db)
    }
}
