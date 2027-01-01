// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 D2c: measure one authenticated range in memory. The only
//! archive read here is the one this call just wrote, never an input file.
//! This framing is private to the measurement, not a backup or a storage format.

use super::{LedgerMaintenanceFailure, Result, failure, finish};
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome, RawSource};
use actingcommand_ledger::{ARCHIVE_MAX_BYTES, ARCHIVE_MAX_RECORDS};
use actingcommand_runtime_database::{DatabaseCode, DatabaseLocation};
use std::io::{Cursor, Read, Write};
use std::time::Instant;
use zip::result::ZipError;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAGIC: &[u8; 8] = b"ACLDGR\0\x01";
const MEMBER: &str = "records.bin";
const CHUNK: usize = 32 * 1024;
// Deflate can expand its input. A fixed slice, not a growing Vec writer,
// bounds the entire ZIP including its directory and end record.
const HEADROOM: u64 = 64 * 1024;
const _: () =
    assert!(12 + ARCHIVE_MAX_RECORDS * 12 + ARCHIVE_MAX_BYTES + HEADROOM <= u32::MAX as u64);

#[derive(Debug)]
pub(super) struct ArchiveSizes {
    pub(super) raw_bytes: u64,
    pub(super) framed_bytes: u64,
    pub(super) archive_bytes: u64,
}

pub(super) fn round_trip(
    first_sequence: u64,
    records: &[Vec<u8>],
    deadline: Instant,
) -> Result<ArchiveSizes> {
    let segment = Segment::new(first_sequence, records, deadline)?;
    let bytes = segment.encode()?;
    segment.verify(&bytes)?;
    Ok(ArchiveSizes {
        raw_bytes: segment.raw,
        framed_bytes: segment.framed,
        archive_bytes: bytes.len() as u64,
    })
}

fn budget() -> LedgerMaintenanceFailure {
    failure(
        DatabaseCode::MaintenanceBudgetExceeded,
        DatabaseLocation::BoundMaintenance,
    )
}

fn overflow() -> LedgerMaintenanceFailure {
    failure(
        DatabaseCode::MaintenanceSizeOverflow,
        DatabaseLocation::BoundMaintenance,
    )
}

fn active(deadline: Instant) -> Result<()> {
    if Instant::now() >= deadline {
        return Err(budget());
    }
    Ok(())
}

fn invalid(reason: &'static str) -> LedgerMaintenanceFailure {
    let mut error = failure(
        HostCode::MaintenanceArchiveFailed,
        HostLocation::VerifyLedgerArchive,
    );
    error.cause.push_str(": ");
    error.cause.push_str(reason);
    error
}

fn codec(error: ZipError, op: IoOp) -> LedgerMaintenanceFailure {
    let mut cause = Outcome::new(ContractCode::ForeignDataError)
        .raw_source(RawSource::Zip)
        .raw_text(error.to_string());
    let reason = match error {
        ZipError::Io(error) => {
            cause = cause.caused_by(Outcome::from_io_error(&error, op));
            "ZIP I/O failed"
        }
        ZipError::FileNotFound => "missing ZIP member",
        ZipError::InvalidArchive(_) => "invalid ZIP structure",
        ZipError::UnsupportedArchive(_) => "unsupported ZIP structure",
    };
    invalid(reason).linked(CauseRelation::CausedBy, cause.codes_only())
}

struct Segment<'a> {
    first: u64,
    records: &'a [Vec<u8>],
    deadline: Instant,
    raw: u64,
    framed: u64,
}

impl<'a> Segment<'a> {
    fn new(first: u64, records: &'a [Vec<u8>], deadline: Instant) -> Result<Self> {
        active(deadline)?;
        if first == 0 || records.is_empty() {
            return Err(failure(
                HostCode::MaintenanceArgumentsInvalid,
                HostLocation::ValidateLedgerMaintenance,
            ));
        }
        let count = records.len() as u64;
        if count > ARCHIVE_MAX_RECORDS {
            return Err(budget());
        }
        first.checked_add(count - 1).ok_or_else(overflow)?;
        let mut raw = 0_u64;
        for record in records {
            active(deadline)?;
            if record.is_empty() {
                return Err(invalid("empty original record"));
            }
            raw = raw.checked_add(record.len() as u64).ok_or_else(overflow)?;
            if raw > ARCHIVE_MAX_BYTES {
                return Err(budget());
            }
        }
        // Magic with version + u32 count, then u64 sequence + u32 byte length
        // on each record. All integers are little endian. The caps above bound
        // the lengths, offsets and count before any conversion to u32.
        let framed = 12 + 12 * count + raw;
        Ok(Self {
            first,
            records,
            deadline,
            raw,
            framed,
        })
    }

    fn encode(&self) -> Result<Vec<u8>> {
        active(self.deadline)?;
        let capacity = usize::try_from(self.framed + HEADROOM).map_err(|_| overflow())?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| invalid("cannot reserve ZIP buffer"))?;
        bytes.resize(capacity, 0);
        active(self.deadline)?;
        let used = self.encode_into(&mut bytes)?;
        bytes.truncate(used);
        Ok(bytes)
    }

    fn encode_into(&self, bytes: &mut [u8]) -> Result<usize> {
        let mut output = Cursor::new(bytes);
        let options = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(6));
        {
            let mut zip = ZipWriter::new(&mut output);
            let encoded = zip
                .start_file(MEMBER, options)
                .map_err(|e| codec(e, IoOp::Write))
                .and_then(|()| self.write_member(&mut zip));
            // Even after an earlier failure, close explicitly and retain both
            // errors. Only finish writes the final sizes, CRC and directory.
            let closed = zip.finish().map(|_| ()).map_err(|e| codec(e, IoOp::Write));
            finish(encoded, closed)?;
        }
        active(self.deadline)?;
        usize::try_from(output.position()).map_err(|_| overflow())
    }

    fn write_member(&self, output: &mut impl Write) -> Result<()> {
        let mut put = |bytes: &[u8]| {
            active(self.deadline)?;
            output
                .write_all(bytes)
                .map_err(|error| codec(error.into(), IoOp::Write))
        };
        put(MAGIC)?;
        put(&(self.records.len() as u32).to_le_bytes())?;
        for (index, record) in self.records.iter().enumerate() {
            put(&(self.first + index as u64).to_le_bytes())?;
            put(&(record.len() as u32).to_le_bytes())?;
            for chunk in record.chunks(CHUNK) {
                put(chunk)?;
            }
        }
        active(self.deadline)
    }

    fn verify(&self, bytes: &[u8]) -> Result<()> {
        active(self.deadline)?;
        if bytes.len() as u64 > self.framed + HEADROOM {
            return Err(budget());
        }
        let directory = check_layout(bytes)?;
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| codec(e, IoOp::Read))?;
        if archive.len() != 1 || archive.offset() != 0 || !archive.comment().is_empty() {
            return Err(invalid("unexpected ZIP container"));
        }
        {
            let mut member = archive.by_index(0).map_err(|e| codec(e, IoOp::Read))?;
            if member.name_raw() != MEMBER.as_bytes()
                || !member.is_file()
                || member.compression() != CompressionMethod::Deflated
                || member.size() != self.framed
                || member.header_start() != 0
                || member.data_start() != LOCAL as u64
                || member.compressed_size() != (directory - LOCAL) as u64
                || member.central_header_start() != directory as u64
            {
                return Err(invalid("unexpected ZIP member"));
            }
            self.verify_member(&mut member)?;
        }
        if archive.into_inner().position() != directory as u64 {
            return Err(invalid("unconsumed ZIP member"));
        }
        active(self.deadline)
    }

    fn verify_member(&self, member: &mut impl Read) -> Result<()> {
        active(self.deadline)?;
        let mut buffer = [0_u8; CHUNK];
        let read_error = |error| codec(ZipError::Io(error), IoOp::Read);
        member.read_exact(&mut buffer[..12]).map_err(read_error)?;
        if &buffer[..8] != MAGIC || buffer[8..12] != (self.records.len() as u32).to_le_bytes() {
            return Err(invalid("wrong framing version or count"));
        }
        for (index, record) in self.records.iter().enumerate() {
            active(self.deadline)?;
            member.read_exact(&mut buffer[..12]).map_err(read_error)?;
            if buffer[..8] != (self.first + index as u64).to_le_bytes()
                || buffer[8..12] != (record.len() as u32).to_le_bytes()
            {
                return Err(invalid("wrong sequence or record length"));
            }
            // The original, not a length read from the ZIP, bounds every read.
            for expected in record.chunks(CHUNK) {
                active(self.deadline)?;
                let actual = &mut buffer[..expected.len()];
                member.read_exact(actual).map_err(read_error)?;
                if actual != expected {
                    return Err(invalid("record bytes differ"));
                }
            }
        }
        // A nonempty read at EOF is also where zip 0.6 checks the CRC.
        active(self.deadline)?;
        if member.read(&mut buffer[..1]).map_err(read_error)? != 0 {
            return Err(invalid("trailing framed bytes"));
        }
        active(self.deadline)
    }
}

// Only the fixed classic ZIP shape produced above is admissible. Check the
// exact end and the bounded metadata before the ZIP reader uses any counts.
// There is no comment, extra field, data descriptor or ZIP64 locator.
const LOCAL: usize = 30 + MEMBER.len();
const DIRECTORY: usize = 46 + MEMBER.len();
const END: usize = 22;

fn check_layout(bytes: &[u8]) -> Result<usize> {
    if bytes.len() <= LOCAL + DIRECTORY + END {
        return Err(invalid("short ZIP"));
    }
    let offset = bytes.len() - DIRECTORY - END;
    let (directory, end) = bytes[offset..].split_at(DIRECTORY);
    if &end[..12] != b"PK\x05\x06\0\0\0\0\x01\0\x01\0"
        || end[12..16] != (DIRECTORY as u32).to_le_bytes()
        || end[16..20] != (offset as u32).to_le_bytes()
        || end[20..] != [0; 2]
    {
        return Err(invalid("invalid ZIP end"));
    }
    // zip reads the central header. Require its flags, method, CRC, lengths
    // and name to agree with the local header too.
    if bytes[4..30] != directory[6..32]
        || bytes[6..8] != [0; 2]
        || bytes[26..28] != (MEMBER.len() as u16).to_le_bytes()
        || directory[30..38] != [0; 8]
        || &bytes[30..LOCAL] != MEMBER.as_bytes()
        || &directory[46..] != MEMBER.as_bytes()
    {
        return Err(invalid("inconsistent ZIP headers"));
    }
    Ok(offset)
}

// Called by the host's existing maintenance gate. The codec itself remains
// private; the only malformed data here is synthetic and stays in memory.
#[cfg(test)]
pub(crate) fn assert_round_trip_contract() {
    use std::time::Duration;

    let by = Instant::now() + Duration::from_secs(120);
    let rows = [vec![0, 10, 255], vec![13, 0]];
    let first = u64::MAX - 1;
    let sizes = round_trip(first, &rows, by).expect("binary records through u64::MAX");
    assert_eq!((sizes.raw_bytes, sizes.framed_bytes), (5, 41));
    let segment = Segment::new(first, &rows, by).expect("range");
    let mut archive = segment.encode().expect("ZIP");
    assert_eq!(sizes.archive_bytes, archive.len() as u64);
    assert!(archive.len() > LOCAL + DIRECTORY + END);

    let mut member = Vec::new();
    segment.write_member(&mut member).expect("framing");
    assert_eq!(&member[..12], b"ACLDGR\0\x01\x02\0\0\0");
    assert_eq!(&member[27..35], &u64::MAX.to_le_bytes());
    for offset in [7, 8, 12, 20, 24, 27] {
        // Version, count, sequence, length, binary data, duplicate sequence.
        member[offset] ^= 1;
        let error = segment
            .verify_member(&mut member.as_slice())
            .expect_err("changed framing");
        assert!(error.outcome().is(HostCode::MaintenanceArchiveFailed));
        member[offset] ^= 1;
    }
    member.push(0);
    assert!(segment.verify_member(&mut member.as_slice()).is_err());
    assert!(segment.verify(&archive[..archive.len() - 1]).is_err());
    let mut extra = archive.clone();
    extra.push(0);
    assert!(segment.verify(&extra).is_err());

    // Agreeing header CRCs, wrong for the data. Reading only the advertised
    // bytes would miss the error; the EOF check must reach the ZIP reader.
    let directory = check_layout(&archive).expect("single member");
    archive[14] ^= 1;
    archive[directory + 16] ^= 1;
    let error = segment.verify(&archive).expect_err("CRC");
    assert!(error.outcome().is(HostCode::MaintenanceArchiveFailed));
    let codec = error.outcome().causes()[0].outcome();
    assert!(codec.is(ContractCode::ForeignDataError));
    assert!(codec.value("raw_text").is_none());
    assert!(codec.causes()[0].outcome().is(ContractCode::ForeignOsError));

    // The pass expires after allocating the output. There is room for the
    // local header alone, so finishing the deflater also fails.
    let expired = Segment {
        deadline: Instant::now(),
        ..segment
    };
    let error = expired
        .encode_into(&mut [0; LOCAL])
        .expect_err("deadline and close");
    assert!(error.outcome().is(DatabaseCode::MaintenanceBudgetExceeded));
    let cleanup = &error.outcome().causes()[0];
    assert_eq!(cleanup.relation().as_str(), "cleanup");
    assert!(cleanup.outcome().is(HostCode::MaintenanceArchiveFailed));
    assert!(
        cleanup.outcome().causes()[0]
            .outcome()
            .is(ContractCode::ForeignDataError)
    );

    for error in [
        round_trip(0, &rows, by).expect_err("zero sequence"),
        round_trip(1, &[], by).expect_err("empty range"),
    ] {
        assert!(error.outcome().is(HostCode::MaintenanceArgumentsInvalid));
    }
    assert!(
        round_trip(1, &[Vec::new()], by)
            .expect_err("empty BLOB")
            .outcome()
            .is(HostCode::MaintenanceArchiveFailed)
    );
    assert!(
        round_trip(u64::MAX, &rows, by)
            .expect_err("overflow")
            .outcome()
            .is(DatabaseCode::MaintenanceSizeOverflow)
    );
    let many = vec![vec![1]; ARCHIVE_MAX_RECORDS as usize + 1];
    let count_limit = round_trip(1, &many[..many.len() - 1], by).expect("exact count limit");
    assert_eq!(count_limit.raw_bytes, ARCHIVE_MAX_RECORDS);
    assert!(
        round_trip(1, &many, by)
            .expect_err("count")
            .outcome()
            .is(DatabaseCode::MaintenanceBudgetExceeded)
    );
    let mut full = vec![vec![0; ARCHIVE_MAX_BYTES as usize]];
    assert_eq!(
        round_trip(1, &full, by).expect("exact cap").raw_bytes,
        ARCHIVE_MAX_BYTES
    );
    full.push(vec![1]);
    assert!(
        round_trip(1, &full, by)
            .expect_err("aggregate")
            .outcome()
            .is(DatabaseCode::MaintenanceBudgetExceeded)
    );
}
