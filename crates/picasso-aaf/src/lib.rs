//! Writes a Picasso Suite timeline as an AAF file (Advanced Authoring Format), which Avid Media
//! Composer, Pro Tools, Premiere Pro, DaVinci Resolve and others import.
//!
//! Written from the AMWA's published AAF Object Specification (v1.1) and AAF Low-Level Container
//! Specification: an AAF file is a Microsoft compound file whose storages are objects (each
//! storage's class id is the object's class) and whose `properties` streams hold their
//! properties. A strong reference is a storage named after its property; a vector or set of them
//! is an index stream and one storage per element; a weak reference names a definition by its
//! key through the root's `referenced properties` table.
//!
//! What is written is the editorial part of the AAF Edit Protocol:
//!
//! * a composition mob for the timeline, with a timecode slot that starts at 01:00:00:00 and one
//!   slot per track (V1..., A1...), each a sequence of source clips, fillers and dissolves;
//! * for each file the timeline uses, a master mob and a file source mob whose descriptor
//!   (CDCI for pictures, PCM for sound, both under a multiple descriptor for a video with sound)
//!   carries a network locator with the file's address, so the receiving editor links to the
//!   media where it is.
//!
//! Mob ids are made from the file path, so the same file has the same master clip in every
//! export. The meta-dictionary is left empty: the classes used are all in the AAF baseline,
//! which readers know. Clips of generated media (titles, bars, solids) and compound clips have
//! no file and are left out; isolated constant video speed, reverse and frame repeat use the
//! AMWA Edit Protocol operations. Grades, unsupported audio retiming and other effects stay in Picasso Suite.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use cfb::CompoundFile;
use picasso_core::{Clip, MediaId, MediaSource, Project, TrackKind};
use uuid::Uuid;

mod read;
pub use read::read_aaf;

/// The file, and what could not be carried.
pub struct Written {
    pub bytes: Vec<u8>,
    /// Clips left out: generated media and compound clips, which have no file.
    pub skipped: usize,
    /// Unsupported audio retiming or transitions adjoining a retimed effect (omitted).
    pub retimed: usize,
}

// --- Identifiers (AUIDs as GUID text; written in the GUID byte order) ---

const fn id(text: &str) -> Uuid {
    match Uuid::try_parse(text) {
        Ok(u) => u,
        Err(_) => Uuid::nil(),
    }
}

/// The class id of an AAF file's root storage.
const ROOT_CLSID: Uuid = id("b3b398a5-1c90-11d4-8053-080036210804");

/// Classes of the AAF baseline (SMPTE labels 06.0e.2b.34.02.06.01.01.0d.01.01.01.01.01.xx.00).
mod class {
    use super::{Uuid, id};
    pub const META_DICTIONARY: Uuid = id("0d010101-0225-0000-060e-2b3402060101");
    pub const HEADER: Uuid = id("0d010101-0101-2f00-060e-2b3402060101");
    pub const IDENTIFICATION: Uuid = id("0d010101-0101-3000-060e-2b3402060101");
    pub const CONTENT_STORAGE: Uuid = id("0d010101-0101-1800-060e-2b3402060101");
    pub const DICTIONARY: Uuid = id("0d010101-0101-2200-060e-2b3402060101");
    pub const DATA_DEFINITION: Uuid = id("0d010101-0101-1b00-060e-2b3402060101");
    pub const PARAMETER_DEFINITION: Uuid = id("0d010101-0101-1d00-060e-2b3402060101");
    pub const CONSTANT_VALUE: Uuid = id("0d010101-0101-3d00-060e-2b3402060101");
    pub const OPERATION_DEFINITION: Uuid = id("0d010101-0101-1c00-060e-2b3402060101");
    pub const COMPOSITION_MOB: Uuid = id("0d010101-0101-3500-060e-2b3402060101");
    pub const MASTER_MOB: Uuid = id("0d010101-0101-3600-060e-2b3402060101");
    pub const SOURCE_MOB: Uuid = id("0d010101-0101-3700-060e-2b3402060101");
    pub const EVENT_MOB_SLOT: Uuid = id("0d010101-0101-3900-060e-2b3402060101");
    pub const TAGGED_VALUE: Uuid = id("0d010101-0101-3f00-060e-2b3402060101");
    pub const COMMENT_MARKER: Uuid = id("0d010101-0101-0800-060e-2b3402060101");
    pub const DESCRIPTIVE_MARKER: Uuid = id("0d010101-0101-4100-060e-2b3402060101");
    pub const TIMELINE_MOB_SLOT: Uuid = id("0d010101-0101-3b00-060e-2b3402060101");
    pub const SEQUENCE: Uuid = id("0d010101-0101-0f00-060e-2b3402060101");
    pub const FILLER: Uuid = id("0d010101-0101-0900-060e-2b3402060101");
    pub const SOURCE_CLIP: Uuid = id("0d010101-0101-1100-060e-2b3402060101");
    pub const TRANSITION: Uuid = id("0d010101-0101-1700-060e-2b3402060101");
    pub const OPERATION_GROUP: Uuid = id("0d010101-0101-0a00-060e-2b3402060101");
    pub const TIMECODE: Uuid = id("0d010101-0101-1400-060e-2b3402060101");
    pub const CDCI_DESCRIPTOR: Uuid = id("0d010101-0101-2800-060e-2b3402060101");
    pub const PCM_DESCRIPTOR: Uuid = id("0d010101-0101-4800-060e-2b3402060101");
    pub const MULTIPLE_DESCRIPTOR: Uuid = id("0d010101-0101-4400-060e-2b3402060101");
    pub const NETWORK_LOCATOR: Uuid = id("0d010101-0101-3200-060e-2b3402060101");
}

/// Data definitions: what kind of essence a component carries.
mod data {
    use super::{Uuid, id};
    pub const PICTURE: Uuid = id("01030202-0100-0000-060e-2b3404010101");
    pub const SOUND: Uuid = id("01030202-0200-0000-060e-2b3404010101");
    pub const DESCRIPTIVE: Uuid = id("01030201-1000-0000-060e-2b3404010101");
    pub const TIMECODE: Uuid = id("01030201-0100-0000-060e-2b3404010101");
}

// AMWA AS-01 §§12.3–12.4, and AAF Object Specification baseline identifiers.
const VIDEO_SPEED: Uuid = id("9d2ea890-0968-11d3-8a38-0050040ef7d2");
const VIDEO_REPEAT: Uuid = id("9d2ea891-0968-11d3-8a38-0050040ef7d2");
const SPEED_RATIO: Uuid = id("72559a80-24d7-11d3-8a50-0050040ef7d2");
const RATIONAL: Uuid = id("03010100-0000-0000-060e-2b3401040101");
const VIDEO_DISSOLVE: Uuid = id("0c3bea40-fc05-11d2-8a29-0050040ef7d2");
const AUDIO_DISSOLVE: Uuid = id("0c3bea41-fc05-11d2-8a29-0050040ef7d2");
const STEREO_GAIN: Uuid = id("9d2ea895-0968-11d3-8a38-0050040ef7d2");
const AMPLITUDE: Uuid = id("e4962321-2267-11d3-8a4c-0050040ef7d2");
/// The AAF Edit Protocol operational pattern.
const EDIT_PROTOCOL: Uuid = id("0d011201-0100-0000-060e-2b3404010105");
/// This program, in the identification list.
const PRODUCT_ID: Uuid = id("5e0d6c3a-8f2b-4f4e-9a51-7c1d2e3f4a5b");

/// Property ids of the AAF baseline.
mod pid {
    pub const META_DICTIONARY: u16 = 0x0001;
    pub const HEADER: u16 = 0x0002;
    pub const BYTE_ORDER: u16 = 0x3b01;
    pub const LAST_MODIFIED: u16 = 0x3b02;
    pub const CONTENT: u16 = 0x3b03;
    pub const DICTIONARY: u16 = 0x3b04;
    pub const VERSION: u16 = 0x3b05;
    pub const IDENTIFICATION_LIST: u16 = 0x3b06;
    pub const OBJECT_MODEL_VERSION: u16 = 0x3b07;
    pub const OPERATIONAL_PATTERN: u16 = 0x3b09;
    pub const COMPANY_NAME: u16 = 0x3c01;
    pub const PRODUCT_NAME: u16 = 0x3c02;
    pub const PRODUCT_VERSION_STRING: u16 = 0x3c04;
    pub const PRODUCT_ID: u16 = 0x3c05;
    pub const DATE: u16 = 0x3c06;
    pub const PLATFORM: u16 = 0x3c08;
    pub const GENERATION_AUID: u16 = 0x3c09;
    pub const MOBS: u16 = 0x1901;
    pub const OPERATION_DEFINITIONS: u16 = 0x2603;
    pub const DATA_DEFINITIONS: u16 = 0x2605;
    pub const IDENTIFICATION: u16 = 0x1b01;
    pub const NAME: u16 = 0x1b02;
    pub const DESCRIPTION: u16 = 0x1b03;
    pub const OP_DATA_DEFINITION: u16 = 0x1e01;
    pub const IS_TIME_WARP: u16 = 0x1e02;
    pub const NUMBER_INPUTS: u16 = 0x1e07;
    pub const BYPASS: u16 = 0x1e08;
    pub const MOB_ID: u16 = 0x4401;
    pub const MOB_NAME: u16 = 0x4402;
    pub const SLOTS: u16 = 0x4403;
    pub const MOB_LAST_MODIFIED: u16 = 0x4404;
    pub const CREATION_TIME: u16 = 0x4405;
    pub const ESSENCE_DESCRIPTION: u16 = 0x4701;
    pub const SLOT_ID: u16 = 0x4801;
    pub const SLOT_NAME: u16 = 0x4802;
    pub const SEGMENT: u16 = 0x4803;
    pub const PHYSICAL_TRACK_NUMBER: u16 = 0x4804;
    pub const EVENT_EDIT_RATE: u16 = 0x4901;
    pub const EVENT_ORIGIN: u16 = 0x4902;
    pub const EVENT_POSITION: u16 = 0x0601;
    pub const EVENT_COMMENT: u16 = 0x0602;
    pub const EDIT_RATE: u16 = 0x4b01;
    pub const ORIGIN: u16 = 0x4b02;
    pub const DATA_DEFINITION: u16 = 0x0201;
    pub const LENGTH: u16 = 0x0202;
    pub const COMPONENTS: u16 = 0x1001;
    pub const SOURCE_ID: u16 = 0x1101;
    pub const SOURCE_MOB_SLOT_ID: u16 = 0x1102;
    pub const START_TIME: u16 = 0x1201;
    pub const OPERATION_GROUP: u16 = 0x1801;
    pub const CUT_POINT: u16 = 0x1802;
    pub const OPERATION: u16 = 0x0b01;
    pub const TC_START: u16 = 0x1501;
    pub const TC_FPS: u16 = 0x1502;
    pub const TC_DROP: u16 = 0x1503;
    pub const LOCATOR: u16 = 0x2f01;
    pub const SAMPLE_RATE: u16 = 0x3001;
    pub const FILE_LENGTH: u16 = 0x3002;
    pub const STORED_HEIGHT: u16 = 0x3202;
    pub const STORED_WIDTH: u16 = 0x3203;
    pub const FRAME_LAYOUT: u16 = 0x320c;
    pub const VIDEO_LINE_MAP: u16 = 0x320d;
    pub const IMAGE_ASPECT_RATIO: u16 = 0x320e;
    pub const COMPONENT_WIDTH: u16 = 0x3301;
    pub const HORIZONTAL_SUBSAMPLING: u16 = 0x3302;
    pub const VERTICAL_SUBSAMPLING: u16 = 0x3308;
    pub const QUANTIZATION_BITS: u16 = 0x3d01;
    pub const AUDIO_SAMPLING_RATE: u16 = 0x3d03;
    pub const CHANNELS: u16 = 0x3d07;
    pub const AVERAGE_BPS: u16 = 0x3d09;
    pub const BLOCK_ALIGN: u16 = 0x3d0a;
    pub const FILE_DESCRIPTORS: u16 = 0x3f01;
    pub const URL_STRING: u16 = 0x4001;
}

/// Tags of the `referenced properties` table: where weak references point.
const TAG_DATA_DEFINITIONS: u16 = 0;
const TAG_OPERATION_DEFINITIONS: u16 = 1;
const TAG_PARAMETER_DEFINITIONS: u16 = 2;
const TAG_TYPE_DEFINITIONS: u16 = 3;

// --- The object model being written ---

enum Value {
    Data(Vec<u8>),
    Strong(Box<Obj>),
    Vector(Vec<Obj>),
    /// A set of objects, each found by the value of its `key_pid` property.
    Set {
        key_pid: u16,
        items: Vec<(Vec<u8>, Obj)>,
    },
    WeakSet {
        tag: u16,
        key_pid: u16,
        keys: Vec<Vec<u8>>,
    },
    Weak {
        tag: u16,
        key_pid: u16,
        key: Vec<u8>,
    },
}

struct Prop {
    pid: u16,
    name: &'static str,
    value: Value,
}

struct Obj {
    class: Uuid,
    props: Vec<Prop>,
}

impl Obj {
    fn new(class: Uuid) -> Self {
        Self {
            class,
            props: Vec::new(),
        }
    }

    fn with(mut self, pid: u16, name: &'static str, value: Value) -> Self {
        self.props.push(Prop { pid, name, value });
        self
    }

    fn data(self, pid: u16, name: &'static str, bytes: Vec<u8>) -> Self {
        self.with(pid, name, Value::Data(bytes))
    }
}

// --- Value encodings (little-endian, as the byte order says) ---

fn text(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn auid(u: Uuid) -> Vec<u8> {
    u.to_bytes_le().to_vec()
}

fn rational(num: u32, den: u32) -> Vec<u8> {
    let (n, d) = (
        i32::try_from(num).unwrap_or(i32::MAX),
        i32::try_from(den).unwrap_or(1),
    );
    [n.to_le_bytes(), d.to_le_bytes()].concat()
}

fn i64_of(v: u64) -> Vec<u8> {
    i64::try_from(v).unwrap_or(i64::MAX).to_le_bytes().to_vec()
}

/// A SMPTE UMID (the mob id): the AAF label, then the material number.
fn mob_id(material: Uuid) -> Vec<u8> {
    let mut out = vec![
        0x06, 0x0a, 0x2b, 0x34, 0x01, 0x01, 0x01, 0x05, 0x01, 0x01, 0x0f, 0x20, 0x13, 0, 0, 0,
    ];
    out.extend(auid(material));
    out
}

/// The id no mob has: the end of a chain of source references.
fn null_mob_id() -> Vec<u8> {
    vec![0; 32]
}

/// A time of day: year, month, day, hour, minute, second, quarter-hundredths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: i16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    fn bytes(self) -> Vec<u8> {
        let mut out = self.year.to_le_bytes().to_vec();
        out.extend([self.month, self.day, self.hour, self.minute, self.second, 0]);
        out
    }

    /// The time from seconds since 1970 (UTC), by the civil calendar.
    pub fn from_unix(secs: u64) -> Self {
        let days = i64::try_from(secs / 86_400).unwrap_or(0);
        let rem = secs % 86_400;
        // Days to a date, as the proleptic Gregorian calendar counts them.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        let small = |v: u64| u8::try_from(v).unwrap_or(0);
        Self {
            year: i16::try_from(year).unwrap_or(1970),
            month: u8::try_from(month).unwrap_or(1),
            day: u8::try_from(day).unwrap_or(1),
            hour: small(rem / 3600),
            minute: small(rem / 60 % 60),
            second: small(rem % 60),
        }
    }

    /// Now, where the clock can be read (not in the browser).
    pub fn now() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            return Self::from_unix(d.as_secs());
        }
        Self::from_unix(1_767_225_600) // 2026-01-01
    }
}

/// A version-4-shaped id made from `parts` (FNV-1a, two ways), so the same input gives the
/// same id: a file keeps its master clip from one export to the next.
fn derived_id(parts: &[&[u8]]) -> Uuid {
    let mut halves = [0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4_u64];
    for (i, h) in halves.iter_mut().enumerate() {
        for part in parts {
            for b in part.iter().chain([0xff_u8, i as u8].iter()) {
                *h ^= u64::from(*b);
                *h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&halves[0].to_be_bytes());
    bytes[8..].copy_from_slice(&halves[1].to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

// --- Writing objects into the compound file ---

/// Stored forms of the property index.
const SF_DATA: u16 = 0x82;
const SF_STRONG: u16 = 0x22;
const SF_STRONG_VECTOR: u16 = 0x32;
const SF_STRONG_SET: u16 = 0x3a;
const SF_WEAK: u16 = 0x02;
const SF_WEAK_SET: u16 = 0x1a;

/// The storage name of property `name` (`Mobs-1901`). A collection's elements add `{n}`, and
/// compound file names hold 31 characters, so a long collection name keeps its first 8 and last
/// 12 characters.
fn storage_name(name: &str, pid: u16, collection: bool) -> String {
    let full = format!("{name}-{pid:x}");
    let limit = if collection { 21 } else { 31 };
    let chars: Vec<char> = full.chars().collect();
    if chars.len() <= limit {
        return full;
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 12..].iter().collect();
    format!("{head}-{tail}")
}

type File = CompoundFile<Cursor<Vec<u8>>>;

fn join(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

fn write_stream(cf: &mut File, path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut s = cf.create_stream(path)?;
    s.write_all(bytes)
}

fn too_long() -> std::io::Error {
    std::io::Error::other("a property value is too long for AAF")
}

/// Writes `obj` into the storage at `path` (which exists): its class, its properties, and the
/// storages of the objects it holds.
fn write_obj(cf: &mut File, path: &str, obj: &Obj) -> std::io::Result<()> {
    cf.set_storage_clsid(path, obj.class)?;
    let mut entries: Vec<u8> = Vec::new();
    let mut values: Vec<u8> = Vec::new();
    for p in &obj.props {
        let (form, bytes) = match &p.value {
            Value::Data(b) => (SF_DATA, b.clone()),
            Value::Strong(child) => {
                let name = storage_name(p.name, p.pid, false);
                let at = join(path, &name);
                cf.create_storage(&at)?;
                write_obj(cf, &at, child)?;
                (SF_STRONG, text(&name))
            }
            Value::Vector(items) => {
                let name = storage_name(p.name, p.pid, true);
                let n = u32::try_from(items.len()).map_err(|_| too_long())?;
                let mut index = Vec::new();
                for v in [n, n, u32::MAX] {
                    index.extend(v.to_le_bytes());
                }
                for (i, item) in items.iter().enumerate() {
                    let at = join(path, &format!("{name}{{{i:x}}}"));
                    cf.create_storage(&at)?;
                    write_obj(cf, &at, item)?;
                    index.extend(u32::try_from(i).map_err(|_| too_long())?.to_le_bytes());
                }
                write_stream(cf, &join(path, &format!("{name} index")), &index)?;
                (SF_STRONG_VECTOR, text(&name))
            }
            Value::Set { key_pid, items } => {
                let name = storage_name(p.name, p.pid, true);
                let n = u32::try_from(items.len()).map_err(|_| too_long())?;
                let key_size = items.first().map_or(16, |(k, _)| k.len());
                let mut index = Vec::new();
                for v in [n, n, u32::MAX] {
                    index.extend(v.to_le_bytes());
                }
                index.extend(key_pid.to_le_bytes());
                index.push(u8::try_from(key_size).map_err(|_| too_long())?);
                for (i, (key, item)) in items.iter().enumerate() {
                    let at = join(path, &format!("{name}{{{i:x}}}"));
                    cf.create_storage(&at)?;
                    write_obj(cf, &at, item)?;
                    index.extend(u32::try_from(i).map_err(|_| too_long())?.to_le_bytes());
                    index.extend(1u32.to_le_bytes());
                    index.extend(key);
                }
                write_stream(cf, &join(path, &format!("{name} index")), &index)?;
                (SF_STRONG_SET, text(&name))
            }
            Value::WeakSet { tag, key_pid, keys } => {
                let name = storage_name(p.name, p.pid, true);
                let mut index = u32::try_from(keys.len())
                    .map_err(|_| too_long())?
                    .to_le_bytes()
                    .to_vec();
                index.extend(tag.to_le_bytes());
                index.extend(key_pid.to_le_bytes());
                index.push(16);
                for key in keys {
                    index.extend(key);
                }
                write_stream(cf, &join(path, &format!("{name} index")), &index)?;
                (SF_WEAK_SET, text(&name))
            }
            Value::Weak { tag, key_pid, key } => {
                let mut b = tag.to_le_bytes().to_vec();
                b.extend(key_pid.to_le_bytes());
                b.push(u8::try_from(key.len()).map_err(|_| too_long())?);
                b.extend(key);
                (SF_WEAK, b)
            }
        };
        entries.extend(p.pid.to_le_bytes());
        entries.extend(form.to_le_bytes());
        entries.extend(
            u16::try_from(bytes.len())
                .map_err(|_| too_long())?
                .to_le_bytes(),
        );
        values.extend(bytes);
    }
    let count = u16::try_from(obj.props.len()).map_err(|_| too_long())?;
    let mut stream = vec![0x4c, 0x20];
    stream.extend(count.to_le_bytes());
    stream.extend(entries);
    stream.extend(values);
    write_stream(cf, &join(path, "properties"), &stream)
}

/// The root's table of where weak references point: Header > Dictionary > DataDefinitions, and
/// Header > Dictionary > OperationDefinitions.
fn referenced_properties() -> Vec<u8> {
    let paths: [&[u16]; 4] = [
        &[pid::HEADER, pid::DICTIONARY, pid::DATA_DEFINITIONS],
        &[pid::HEADER, pid::DICTIONARY, pid::OPERATION_DEFINITIONS],
        &[pid::HEADER, pid::DICTIONARY, 0x2604],
        &[pid::META_DICTIONARY, 0x0004],
    ];
    let total: usize = paths.iter().map(|p| p.len() + 1).sum();
    let mut out = vec![0x4c];
    out.extend(u16::try_from(paths.len()).unwrap_or(0).to_le_bytes());
    out.extend(u32::try_from(total).unwrap_or(0).to_le_bytes());
    for path in paths {
        for p in path {
            out.extend(p.to_le_bytes());
        }
        out.extend(0u16.to_le_bytes());
    }
    out
}

// --- Building the objects of a timeline ---

fn data_def(kind: Uuid) -> Value {
    Value::Weak {
        tag: TAG_DATA_DEFINITIONS,
        key_pid: pid::IDENTIFICATION,
        key: auid(kind),
    }
}

fn definition(class: Uuid, ident: Uuid, name: &str, description: &str) -> Obj {
    Obj::new(class)
        .data(pid::IDENTIFICATION, "Identification", auid(ident))
        .data(pid::NAME, "Name", text(name))
        .data(pid::DESCRIPTION, "Description", text(description))
}

fn dictionary() -> Obj {
    let defs = [
        (data::PICTURE, "Picture", "Picture data"),
        (data::SOUND, "Sound", "Sound data"),
        (data::TIMECODE, "Timecode", "Timecode data"),
        (
            data::DESCRIPTIVE,
            "DescriptiveMetadata",
            "Descriptive metadata",
        ),
    ];
    let data_defs = defs
        .iter()
        .map(|(u, n, d)| (auid(*u), definition(class::DATA_DEFINITION, *u, n, d)))
        .collect();
    let ops = [
        (VIDEO_DISSOLVE, "Video Dissolve", data::PICTURE),
        (AUDIO_DISSOLVE, "Mono Audio Dissolve", data::SOUND),
    ];
    let mut op_defs: Vec<_> = ops
        .iter()
        .map(|(u, n, kind)| {
            let obj = definition(class::OPERATION_DEFINITION, *u, n, n)
                .with(pid::OP_DATA_DEFINITION, "DataDefinition", data_def(*kind))
                .data(pid::IS_TIME_WARP, "IsTimeWarp", vec![0])
                .data(
                    pid::NUMBER_INPUTS,
                    "NumberInputs",
                    2i32.to_le_bytes().to_vec(),
                )
                .data(pid::BYPASS, "Bypass", 1u32.to_le_bytes().to_vec());
            (auid(*u), obj)
        })
        .collect();
    for (operation, name) in [
        (VIDEO_SPEED, "VideoSpeedControl"),
        (VIDEO_REPEAT, "VideoRepeat"),
    ] {
        let mut obj = definition(class::OPERATION_DEFINITION, operation, name, name)
            .with(
                pid::OP_DATA_DEFINITION,
                "DataDefinition",
                data_def(data::PICTURE),
            )
            .data(pid::IS_TIME_WARP, "IsTimeWarp", vec![1])
            .data(
                pid::NUMBER_INPUTS,
                "NumberInputs",
                1i32.to_le_bytes().to_vec(),
            )
            .data(pid::BYPASS, "Bypass", 1u32.to_le_bytes().to_vec());
        if operation == VIDEO_SPEED {
            obj = obj.with(
                0x1e09,
                "ParametersDefined",
                Value::WeakSet {
                    tag: TAG_PARAMETER_DEFINITIONS,
                    key_pid: pid::IDENTIFICATION,
                    keys: vec![auid(SPEED_RATIO)],
                },
            );
        }
        op_defs.push((auid(operation), obj));
    }
    let gain = definition(
        class::OPERATION_DEFINITION,
        STEREO_GAIN,
        "StereoAudioGain",
        "Stereo Audio Gain",
    )
    .with(
        pid::OP_DATA_DEFINITION,
        "DataDefinition",
        data_def(data::SOUND),
    )
    .data(pid::IS_TIME_WARP, "IsTimeWarp", vec![0])
    .data(
        pid::NUMBER_INPUTS,
        "NumberInputs",
        1i32.to_le_bytes().to_vec(),
    )
    .data(pid::BYPASS, "Bypass", 1u32.to_le_bytes().to_vec())
    .with(
        0x1e09,
        "ParametersDefined",
        Value::WeakSet {
            tag: TAG_PARAMETER_DEFINITIONS,
            key_pid: pid::IDENTIFICATION,
            keys: vec![auid(AMPLITUDE)],
        },
    );
    op_defs.push((auid(STEREO_GAIN), gain));
    let amplitude_parameter = definition(
        class::PARAMETER_DEFINITION,
        AMPLITUDE,
        "Amplitude",
        "Linear audio amplitude",
    )
    .with(
        0x1f01,
        "Type",
        Value::Weak {
            tag: TAG_TYPE_DEFINITIONS,
            key_pid: 0x0005,
            key: auid(RATIONAL),
        },
    );
    let speed_parameter = definition(
        class::PARAMETER_DEFINITION,
        SPEED_RATIO,
        "SpeedRatio",
        "Speed Ratio",
    )
    .with(
        0x1f01,
        "Type",
        Value::Weak {
            tag: TAG_TYPE_DEFINITIONS,
            key_pid: 0x0005,
            key: auid(RATIONAL),
        },
    );
    Obj::new(class::DICTIONARY)
        .with(
            0x2604,
            "ParameterDefinitions",
            Value::Set {
                key_pid: pid::IDENTIFICATION,
                items: vec![
                    (auid(SPEED_RATIO), speed_parameter),
                    (auid(AMPLITUDE), amplitude_parameter),
                ],
            },
        )
        .with(
            pid::OPERATION_DEFINITIONS,
            "OperationDefinitions",
            Value::Set {
                key_pid: pid::IDENTIFICATION,
                items: op_defs,
            },
        )
        .with(
            pid::DATA_DEFINITIONS,
            "DataDefinitions",
            Value::Set {
                key_pid: pid::IDENTIFICATION,
                items: data_defs,
            },
        )
}

/// A mob with its slots.
fn mob(class: Uuid, id: &[u8], name: &str, slots: Vec<Obj>, now: Stamp) -> Obj {
    Obj::new(class)
        .data(pid::MOB_ID, "MobID", id.to_vec())
        .data(pid::MOB_NAME, "Name", text(name))
        .data(pid::CREATION_TIME, "CreationTime", now.bytes())
        .data(pid::MOB_LAST_MODIFIED, "LastModified", now.bytes())
        .with(pid::SLOTS, "Slots", Value::Vector(slots))
}

fn slot(id: u32, name: &str, rate: (u32, u32), track: Option<u32>, segment: Obj) -> Obj {
    let mut obj = Obj::new(class::TIMELINE_MOB_SLOT)
        .data(pid::SLOT_ID, "SlotID", id.to_le_bytes().to_vec())
        .data(pid::SLOT_NAME, "SlotName", text(name))
        .data(pid::EDIT_RATE, "EditRate", rational(rate.0, rate.1))
        .data(pid::ORIGIN, "Origin", i64_of(0));
    if let Some(n) = track {
        obj = obj.data(
            pid::PHYSICAL_TRACK_NUMBER,
            "PhysicalTrackNumber",
            n.to_le_bytes().to_vec(),
        );
    }
    obj.with(pid::SEGMENT, "Segment", Value::Strong(Box::new(segment)))
}

/// A baseline AAF event slot carrying the timeline's markers, with explicit event positions.
/// Marker colours have no standard Event/CommentMarker field; the receiving editor chooses one.
/// AAF has no portable baseline marker-display colour property. Store Picasso's palette index
/// in a standard Component.UserComments TaggedValue; other editors may ignore the named tag.
const MARKER_COLOR_TAG: &str = "PicassoSuite.MarkerColorIndex";
const INT32_TYPE: Uuid = id("01010700-0000-0000-060e-2b3401040101");
fn marker_color_tag(color: u8) -> Obj {
    let mut value = vec![0x4c];
    value.extend(auid(INT32_TYPE));
    value.extend(i32::from(color % picasso_core::project::MARKER_COLORS).to_le_bytes());
    Obj::new(class::TAGGED_VALUE)
        .data(0x5001, "Name", text(MARKER_COLOR_TAG))
        .data(0x5003, "Value", value)
}

fn marker_slot(id: u32, rate: (u32, u32), source_markers: &[picasso_core::Marker]) -> Option<Obj> {
    let mut markers = source_markers.iter().collect::<Vec<_>>();
    markers.sort_by_key(|m| m.frame);
    let events = markers
        .into_iter()
        .map(|m| {
            Obj::new(class::COMMENT_MARKER)
                .with(
                    pid::DATA_DEFINITION,
                    "DataDefinition",
                    data_def(data::DESCRIPTIVE),
                )
                .data(pid::LENGTH, "Length", i64_of(0))
                .data(pid::EVENT_POSITION, "Position", i64_of(m.frame))
                .data(pid::EVENT_COMMENT, "Comment", text(&m.name))
                .with(
                    0x0204,
                    "UserComments",
                    Value::Vector(vec![marker_color_tag(m.color)]),
                )
        })
        .collect::<Vec<_>>();
    if events.is_empty() {
        return None;
    }
    let sequence = Obj::new(class::SEQUENCE)
        .with(
            pid::DATA_DEFINITION,
            "DataDefinition",
            data_def(data::DESCRIPTIVE),
        )
        .data(
            pid::LENGTH,
            "Length",
            i64_of(source_markers.iter().map(|m| m.frame).max().unwrap_or(0)),
        )
        .with(pid::COMPONENTS, "Components", Value::Vector(events));
    Some(
        Obj::new(class::EVENT_MOB_SLOT)
            .data(pid::SLOT_ID, "SlotID", id.to_le_bytes().to_vec())
            .data(pid::SLOT_NAME, "SlotName", text("Markers"))
            .data(pid::EVENT_EDIT_RATE, "EditRate", rational(rate.0, rate.1))
            .data(pid::EVENT_ORIGIN, "EventSlotOrigin", i64_of(0))
            .with(pid::SEGMENT, "Segment", Value::Strong(Box::new(sequence))),
    )
}

fn source_clip(kind: Uuid, length: u64, start: u64, source: &[u8], source_slot: u32) -> Obj {
    Obj::new(class::SOURCE_CLIP)
        .with(pid::DATA_DEFINITION, "DataDefinition", data_def(kind))
        .data(pid::LENGTH, "Length", i64_of(length))
        .data(pid::START_TIME, "StartTime", i64_of(start))
        .data(pid::SOURCE_ID, "SourceID", source.to_vec())
        .data(
            pid::SOURCE_MOB_SLOT_ID,
            "SourceMobSlotID",
            source_slot.to_le_bytes().to_vec(),
        )
}

/// A constant AAF speed ratio is output/input duration (and negative for reverse). Freeze is
/// VideoRepeat with precisely one input picture; it has no zero-speed parameter.
fn retime_video(length: u64, input: Obj, speed: f32, reverse: bool, freeze: bool) -> Obj {
    let operation = if freeze { VIDEO_REPEAT } else { VIDEO_SPEED };
    let mut group = Obj::new(class::OPERATION_GROUP)
        .with(
            pid::DATA_DEFINITION,
            "DataDefinition",
            data_def(data::PICTURE),
        )
        .data(pid::LENGTH, "Length", i64_of(length))
        .with(
            pid::OPERATION,
            "Operation",
            Value::Weak {
                tag: TAG_OPERATION_DEFINITIONS,
                key_pid: pid::IDENTIFICATION,
                key: auid(operation),
            },
        )
        .with(0x0b02, "InputSegments", Value::Vector(vec![input]));
    if !freeze {
        // A valid project speed is between .05 and 20, so its exact binary f32 rational fits
        // in two signed 32-bit integers. Avoid drifting source handles on long edits.
        let bits = speed
            .clamp(picasso_core::MIN_SPEED, picasso_core::MAX_SPEED)
            .to_bits();
        let exponent = ((bits >> 23) & 0xff) as i32 - 127;
        let mut numerator = 1i32 << (23 - exponent);
        let mut denominator = ((bits & 0x7f_ffff) | 0x80_0000) as i32;
        let mut a = numerator;
        let mut b = denominator;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        numerator /= a.max(1);
        denominator /= a.max(1);
        if reverse {
            numerator = -numerator;
        }
        let mut value = vec![0x4c];
        value.extend(auid(RATIONAL));
        value.extend(numerator.to_le_bytes());
        value.extend(denominator.to_le_bytes());
        let parameter = Obj::new(class::CONSTANT_VALUE)
            .data(0x4c01, "Definition", auid(SPEED_RATIO))
            .data(0x4d01, "Value", value);
        group = group.with(
            0x0b03,
            "Parameters",
            Value::Set {
                key_pid: pid::IDENTIFICATION,
                items: vec![(auid(SPEED_RATIO), parameter)],
            },
        );
    }
    group
}

/// Standard AAF stereo gain, matching the stereo PCM descriptor authored here.
/// Amplitude is a linear multiplier, not a decibel value.
fn audio_gain(length: u64, input: Obj, gain_db: f32) -> Obj {
    let amplitude = if gain_db <= picasso_core::MIN_GAIN_DB {
        0.0
    } else {
        10f64.powf(f64::from(gain_db) / 20.0)
    };
    let denominator = 100_000_000i32;
    let numerator = (amplitude * f64::from(denominator)).round() as i32;
    let mut value = vec![0x4c];
    value.extend(auid(RATIONAL));
    value.extend(numerator.to_le_bytes());
    value.extend(denominator.to_le_bytes());
    let parameter = Obj::new(class::CONSTANT_VALUE)
        .data(0x4c01, "Definition", auid(AMPLITUDE))
        .data(0x4d01, "Value", value);
    Obj::new(class::OPERATION_GROUP)
        .with(
            pid::DATA_DEFINITION,
            "DataDefinition",
            data_def(data::SOUND),
        )
        .data(pid::LENGTH, "Length", i64_of(length))
        .with(
            pid::OPERATION,
            "Operation",
            Value::Weak {
                tag: TAG_OPERATION_DEFINITIONS,
                key_pid: pid::IDENTIFICATION,
                key: auid(STEREO_GAIN),
            },
        )
        .with(0x0b02, "InputSegments", Value::Vector(vec![input]))
        .with(
            0x0b03,
            "Parameters",
            Value::Set {
                key_pid: pid::IDENTIFICATION,
                items: vec![(auid(AMPLITUDE), parameter)],
            },
        )
}
fn filler(kind: Uuid, length: u64) -> Obj {
    Obj::new(class::FILLER)
        .with(pid::DATA_DEFINITION, "DataDefinition", data_def(kind))
        .data(pid::LENGTH, "Length", i64_of(length))
}

fn transition(kind: Uuid, length: u64) -> Obj {
    let operation = if kind == data::SOUND {
        AUDIO_DISSOLVE
    } else {
        VIDEO_DISSOLVE
    };
    let group = Obj::new(class::OPERATION_GROUP)
        .with(pid::DATA_DEFINITION, "DataDefinition", data_def(kind))
        .data(pid::LENGTH, "Length", i64_of(length))
        .with(
            pid::OPERATION,
            "Operation",
            Value::Weak {
                tag: TAG_OPERATION_DEFINITIONS,
                key_pid: pid::IDENTIFICATION,
                key: auid(operation),
            },
        );
    Obj::new(class::TRANSITION)
        .with(pid::DATA_DEFINITION, "DataDefinition", data_def(kind))
        .data(pid::LENGTH, "Length", i64_of(length))
        .data(pid::CUT_POINT, "CutPoint", i64_of(length / 2))
        .with(
            pid::OPERATION_GROUP,
            "OperationGroup",
            Value::Strong(Box::new(group)),
        )
}

fn locator(url: &str) -> Value {
    Value::Vector(vec![Obj::new(class::NETWORK_LOCATOR).data(
        pid::URL_STRING,
        "URLString",
        text(url),
    )])
}

/// How a file of the timeline is used: its picture, its sound, or both.
struct FileUse {
    path: String,
    name: String,
    picture: bool,
    sound: bool,
    /// Frames of the file (its length, or as far as the clips reach).
    length: u64,
}

impl FileUse {
    /// The master mob's slots: the picture is slot 1, the sound slot 1 or 2.
    fn picture_slot(&self) -> u32 {
        1
    }

    fn sound_slot(&self) -> u32 {
        if self.picture { 2 } else { 1 }
    }

    fn master_id(&self) -> Vec<u8> {
        mob_id(derived_id(&[b"master", self.path.as_bytes()]))
    }

    fn file_id(&self) -> Vec<u8> {
        mob_id(derived_id(&[b"file", self.path.as_bytes()]))
    }
}

fn descriptor(project: &Project, f: &FileUse, url: &str) -> Obj {
    let rate = (project.fps.num, project.fps.den);
    let fps = project.fps.as_f64().max(1.0);
    let samples = (f.length as f64 * 48_000.0 / fps).round() as u64;
    let picture = || {
        Obj::new(class::CDCI_DESCRIPTOR)
            .data(pid::SAMPLE_RATE, "SampleRate", rational(rate.0, rate.1))
            .data(pid::FILE_LENGTH, "Length", i64_of(f.length))
            .data(
                pid::STORED_HEIGHT,
                "StoredHeight",
                project.height.to_le_bytes().to_vec(),
            )
            .data(
                pid::STORED_WIDTH,
                "StoredWidth",
                project.width.to_le_bytes().to_vec(),
            )
            .data(pid::FRAME_LAYOUT, "FrameLayout", vec![0]) // full frame
            .data(
                pid::VIDEO_LINE_MAP,
                "VideoLineMap",
                [0i32.to_le_bytes(), 0i32.to_le_bytes()].concat(),
            )
            .data(
                pid::IMAGE_ASPECT_RATIO,
                "ImageAspectRatio",
                rational(project.width, project.height.max(1)),
            )
            .data(
                pid::COMPONENT_WIDTH,
                "ComponentWidth",
                8u32.to_le_bytes().to_vec(),
            )
            .data(
                pid::HORIZONTAL_SUBSAMPLING,
                "HorizontalSubsampling",
                2u32.to_le_bytes().to_vec(),
            )
            .data(
                pid::VERTICAL_SUBSAMPLING,
                "VerticalSubsampling",
                2u32.to_le_bytes().to_vec(),
            )
            .with(pid::LOCATOR, "Locator", locator(url))
    };
    let sound = || {
        Obj::new(class::PCM_DESCRIPTOR)
            .data(pid::SAMPLE_RATE, "SampleRate", rational(48_000, 1))
            .data(pid::FILE_LENGTH, "Length", i64_of(samples))
            .data(
                pid::AUDIO_SAMPLING_RATE,
                "AudioSamplingRate",
                rational(48_000, 1),
            )
            .data(pid::CHANNELS, "Channels", 2u32.to_le_bytes().to_vec())
            .data(
                pid::QUANTIZATION_BITS,
                "QuantizationBits",
                16u32.to_le_bytes().to_vec(),
            )
            .data(pid::BLOCK_ALIGN, "BlockAlign", 4u16.to_le_bytes().to_vec())
            .data(
                pid::AVERAGE_BPS,
                "AverageBPS",
                192_000u32.to_le_bytes().to_vec(),
            )
            .with(pid::LOCATOR, "Locator", locator(url))
    };
    match (f.picture, f.sound) {
        (true, true) => Obj::new(class::MULTIPLE_DESCRIPTOR)
            .data(pid::SAMPLE_RATE, "SampleRate", rational(rate.0, rate.1))
            .data(pid::FILE_LENGTH, "Length", i64_of(f.length))
            .with(pid::LOCATOR, "Locator", locator(url))
            .with(
                pid::FILE_DESCRIPTORS,
                "FileDescriptors",
                Value::Vector(vec![picture(), sound()]),
            ),
        (false, true) => sound(),
        _ => picture(),
    }
}

/// The master mob and file source mob of a file.
fn media_mobs(project: &Project, f: &FileUse, now: Stamp) -> [Obj; 2] {
    let rate = (project.fps.num, project.fps.den);
    let url = picasso_core::otio::file_url(&f.path);
    let mut kinds = Vec::new();
    if f.picture {
        kinds.push((data::PICTURE, f.picture_slot()));
    }
    if f.sound {
        kinds.push((data::SOUND, f.sound_slot()));
    }
    let file_slots = kinds
        .iter()
        .map(|(kind, n)| {
            slot(
                *n,
                "",
                rate,
                Some(*n),
                source_clip(*kind, f.length, 0, &null_mob_id(), 0),
            )
        })
        .collect();
    let master_slots = kinds
        .iter()
        .map(|(kind, n)| {
            slot(
                *n,
                "",
                rate,
                Some(*n),
                source_clip(*kind, f.length, 0, &f.file_id(), *n),
            )
        })
        .collect();
    let file = mob(class::SOURCE_MOB, &f.file_id(), &f.name, file_slots, now).with(
        pid::ESSENCE_DESCRIPTION,
        "EssenceDescription",
        Value::Strong(Box::new(descriptor(project, f, &url))),
    );
    let master = mob(
        class::MASTER_MOB,
        &f.master_id(),
        &f.name,
        master_slots,
        now,
    );
    [master, file]
}

/// A referenced composition is a true lower-level mob. Each parent SourceClip names exactly
/// one picture or sound slot. Normal-speed top-level multilayer placements are projected to
/// aligned record tracks referencing each distinct lower-level source slot (not flattened or
/// represented by an ambiguous single SourceClip).
#[derive(Clone)]
struct NestedUse {
    timeline: u64,
    slots: Vec<(TrackKind, picasso_core::TrackId)>,
    length: u64,
    id: Vec<u8>,
}
fn plain_expansion(clip: &Clip) -> bool {
    clip.opacity == 1.0
        && clip.transform == picasso_core::Transform::default()
        && clip.blend == picasso_core::BlendMode::Normal
        && clip.grade == picasso_core::ColorGrade::default()
        && clip.nodes.is_empty()
        && clip.effects.is_empty()
        && clip.ofx_effects.is_empty()
        && clip.keyframes.is_empty()
        && clip.audio == picasso_core::ClipAudio::default()
        && clip.voice_dip.is_none()
        && clip.stabilization == picasso_core::StabilizationSettings::default()
}
impl NestedUse {
    fn expanded(&self) -> bool {
        self.slots.len() > 1
    }
    fn count(&self, kind: TrackKind) -> usize {
        self.slots.iter().filter(|(k, _)| *k == kind).count()
    }
    fn slot(&self, kind: TrackKind, ordinal: usize) -> Option<u32> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, (k, _))| *k == kind)
            .nth(ordinal)
            .map(|(i, _)| i as u32 + 1)
    }
    fn valid_expanded(&self, clip: &Clip, track: &picasso_core::Track) -> bool {
        !track.muted
            && (track.kind != TrackKind::Video || track.picture)
            && clip.enabled
            && plain_expansion(clip)
            && track.gain_db == 0.0
            && track.pan == 0.0
            && track.fx.is_plain()
            && !track.solo
            && track.audio_output.is_none()
            && clip.speed == 1.0
            && !clip.reverse
            && !clip.freeze
            && clip.transition.is_none()
            && (self.count(TrackKind::Audio) == 0 || clip.sound)
            && clip
                .source_in
                .checked_add(clip.source_span())
                .is_some_and(|end| end <= self.length)
    }
}

fn nested_uses(project: &Project) -> BTreeMap<MediaId, NestedUse> {
    fn simple(clip: &Clip) -> bool {
        clip.speed == 1.0 && !clip.reverse && !clip.freeze
    }
    fn visit(
        project: &Project,
        clip: &Clip,
        track_kind: TrackKind,
        active: &mut Vec<u64>,
        depth: usize,
        uses: &mut BTreeMap<MediaId, NestedUse>,
    ) -> bool {
        let Some(media) = project.media(clip.media) else {
            return false;
        };
        let MediaSource::Compound { timeline, .. } = media.source else {
            return matches!(
                media.source,
                MediaSource::Video { .. } | MediaSource::Image { .. } | MediaSource::Audio { .. }
            );
        };
        if track_kind != media.source.track_kind()
            || (track_kind == TrackKind::Audio && !simple(clip))
            || !clip.speed.is_finite()
            || !(picasso_core::MIN_SPEED..=picasso_core::MAX_SPEED).contains(&clip.speed)
            || depth >= picasso_core::otio::MAX_NESTING
            || active.contains(&timeline)
        {
            return false;
        }
        if let Some(n) = uses.get(&clip.media) {
            return !n.expanded()
                || (depth == 0
                    && simple(clip)
                    && (n.count(TrackKind::Audio) == 0 || clip.sound)
                    && clip.enabled
                    && clip.transition.is_none());
        }
        let Some(nested) = project
            .timelines
            .iter()
            .find(|t| t.id == timeline && t.compound)
        else {
            return false;
        };
        let nonempty: Vec<_> = [TrackKind::Video, TrackKind::Audio]
            .into_iter()
            .flat_map(|kind| {
                nested
                    .tracks
                    .iter()
                    .filter(move |t| t.kind == kind && !t.clips.is_empty())
            })
            .collect();
        if nonempty.is_empty() || !nonempty.iter().any(|t| t.kind == track_kind) {
            return false;
        }
        let expanded = nonempty.len() > 1;
        let has_audio = nonempty.iter().any(|t| t.kind == TrackKind::Audio);
        // Editable plain cuts only. A parent multilayer clip is expanded into a distinct
        // parallel source reference per lane; no transition or retime is approximated.
        // Video leaves must be picture-only (explicit audio lanes carry their sound).
        if expanded
            && (nonempty.len() > 32
                || depth != 0
                || !simple(clip)
                || (has_audio && !clip.sound)
                || !clip.enabled
                || clip.transition.is_some()
                || nonempty
                    .iter()
                    .filter(|t| t.kind == TrackKind::Video)
                    .flat_map(|t| &t.clips)
                    .any(|c| {
                        c.sound
                            && !matches!(
                                project.media(c.media).map(|m| &m.source),
                                Some(MediaSource::Image { .. })
                            )
                    }))
        {
            return false;
        }
        if nonempty.iter().any(|t| {
            t.muted
                || (t.kind == TrackKind::Video && !t.picture)
                || (expanded
                    && (t.solo
                        || t.gain_db != 0.0
                        || t.pan != 0.0
                        || !t.fx.is_plain()
                        || t.audio_output.is_some()))
        }) {
            return false;
        }
        let actual = nonempty
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0);
        let length = media.length.unwrap_or(actual);
        if length == 0
            || clip
                .source_in
                .checked_add(clip.source_span())
                .is_none_or(|end| end > length)
            || nonempty.iter().any(|t| {
                t.clips.iter().any(|c| {
                    c.end() > length
                        || !c.enabled
                        || (expanded
                            && (!simple(c) || c.transition.is_some() || !plain_expansion(c)))
                })
            })
        {
            return false;
        }
        active.push(timeline);
        let mut branch = uses.clone();
        let ok = nonempty.iter().all(|t| {
            t.clips
                .iter()
                .all(|c| visit(project, c, t.kind, active, depth + 1, &mut branch))
        });
        active.pop();
        if !ok {
            return false;
        }
        let id = mob_id(derived_id(&[
            b"nested composition",
            project.name.as_bytes(),
            &timeline.to_le_bytes(),
        ]));
        branch.insert(
            clip.media,
            NestedUse {
                timeline,
                slots: nonempty.iter().map(|t| (t.kind, t.id)).collect(),
                length,
                id,
            },
        );
        *uses = branch;
        true
    }
    let mut uses = BTreeMap::new();
    for track in &project.tracks {
        for clip in &track.clips {
            visit(project, clip, track.kind, &mut Vec::new(), 0, &mut uses);
        }
    }
    uses
}

/// A piece of a composition track before it is written.
enum Piece {
    Clip {
        media: MediaId,
        start: u64,
        length: u64,
        retime: Option<(f32, bool, bool, u64)>,
        gain: Option<f32>,
    },
    Gap(u64),
    Dissolve(u64),
}

/// The pieces of a track: clips of files, gaps (and clips without a file), and dissolves
/// centred on cuts where both clips have the media frames the dissolve needs.
#[allow(clippy::too_many_arguments)] // Explicit lane visibility and source maps share one bounded projection.
fn pieces(
    track: &picasso_core::Track,
    files: &BTreeMap<MediaId, FileUse>,
    nested: &BTreeMap<MediaId, NestedUse>,
    allow_expanded: bool,
    inactive: bool,
    ordinal: usize,
    skipped: &mut usize,
    retimed: &mut usize,
) -> Vec<Piece> {
    let mut clips: Vec<&Clip> = track.clips.iter().collect();
    clips.sort_by_key(|c| c.start);
    let mut out: Vec<Piece> = Vec::new();
    let mut cursor = 0;
    let mut last: Option<&Clip> = None;
    for clip in clips {
        let compound = nested.get(&clip.media);
        if inactive || !clip.enabled || (track.kind == TrackKind::Audio && !clip.sound) {
            *skipped += 1;
            if clip.start > cursor {
                out.push(Piece::Gap(clip.start - cursor));
            }
            out.push(Piece::Gap(clip.duration));
            cursor = cursor.max(clip.end());
            last = None;
            continue;
        }
        let gain = if track.kind == TrackKind::Audio && clip.audio.gain_db != 0.0 {
            if !clip.audio.gain_db.is_finite()
                || !(picasso_core::MIN_GAIN_DB..=picasso_core::MAX_GAIN_DB)
                    .contains(&clip.audio.gain_db)
            {
                *skipped += 1;
                if clip.start > cursor {
                    out.push(Piece::Gap(clip.start - cursor));
                }
                out.push(Piece::Gap(clip.duration));
                cursor = cursor.max(clip.end());
                last = None;
                continue;
            }
            Some(clip.audio.gain_db)
        } else {
            None
        };

        if !files.contains_key(&clip.media) && compound.is_none()
            || compound.is_some_and(|n| {
                n.slot(track.kind, ordinal).is_none()
                    || (n.expanded() && (!allow_expanded || !n.valid_expanded(clip, track)))
                    || (track.kind == TrackKind::Audio
                        && (clip.speed != 1.0 || clip.reverse || clip.freeze))
            })
        {
            *skipped += 1;
            if track.kind == TrackKind::Audio && (clip.speed != 1.0 || clip.reverse || clip.freeze)
            {
                *retimed += 1;
            }
            if clip.start > cursor {
                out.push(Piece::Gap(clip.start - cursor));
            }
            out.push(Piece::Gap(clip.duration));
            cursor = cursor.max(clip.end());
            last = None;
            continue;
        }
        if clip.start > cursor {
            out.push(Piece::Gap(clip.start - cursor));
        }
        let changed = (clip.speed - 1.0).abs() > 1e-4 || clip.reverse || clip.freeze;
        if changed && track.kind == TrackKind::Audio {
            *retimed += 1;
            out.push(Piece::Gap(clip.duration));
            cursor = clip.end();
            last = None;
            continue;
        }
        let retime = if changed {
            Some((clip.speed, clip.reverse, clip.freeze, clip.source_span()))
        } else {
            None
        };
        let mut start = clip.source_in;
        let mut length = clip.duration;
        // A dissolve takes half its frames from before the cut and half from after it: the
        // clip before runs on past the cut and this one starts earlier, by those halves.
        let dissolve = last
            .filter(|l| l.end() == clip.start)
            .and_then(|l| picasso_core::transition_frames(l, clip));
        if let (
            Some(frames),
            Some(Piece::Clip {
                length: prev_len,
                start: prev_start,
                media,
                retime: prior_retime,
                ..
            }),
        ) = (dissolve, out.last_mut())
        {
            let (before, after) = (frames / 2, frames - frames / 2);
            let prev_room = files
                .get(media)
                .map(|f| f.length)
                .or_else(|| nested.get(media).map(|n| n.length))
                .is_some_and(|length| *prev_start + *prev_len + after <= length);
            if clip.transition.is_some_and(|t| {
                t.kind != picasso_core::TransitionKind::CrossDissolve || !t.settings.is_default()
            }) {
                *skipped += 1;
            } else if retime.is_some()
                || prior_retime.is_some()
                || compound.is_some_and(NestedUse::expanded)
                || nested.get(media).is_some_and(NestedUse::expanded)
            {
                *retimed += 1;
            } else if before <= start && prev_room && after <= length {
                *prev_len += after;
                start -= before;
                length += before;
                out.push(Piece::Dissolve(frames));
            } else {
                *skipped += 1;
            }
        }
        out.push(Piece::Clip {
            media: clip.media,
            start,
            length,
            retime,
            gain,
        });
        cursor = cursor.max(clip.end());
        last = Some(clip);
    }
    out
}

/// The files the timeline's clips use, with what of them is used.
fn files_used(project: &Project) -> BTreeMap<MediaId, FileUse> {
    let nested = nested_uses(project);
    let nested_ids: std::collections::HashSet<_> = nested.values().map(|n| n.timeline).collect();
    let mut files: BTreeMap<MediaId, FileUse> = BTreeMap::new();
    for track in project.tracks.iter().chain(
        project
            .timelines
            .iter()
            .filter(|t| nested_ids.contains(&t.id))
            .flat_map(|t| &t.tracks),
    ) {
        for clip in &track.clips {
            let Some(media) = project.media(clip.media) else {
                continue;
            };
            let path = match &media.source {
                MediaSource::Video { path }
                | MediaSource::Audio { path }
                | MediaSource::Image { path } => path,
                _ => continue,
            };
            if path.trim().is_empty() || path.chars().any(char::is_control) {
                continue;
            }
            let audio_file = matches!(media.source, MediaSource::Audio { .. });
            let reach = clip.source_in + clip.source_span() + clip.duration;
            let f = files.entry(clip.media).or_insert_with(|| FileUse {
                path: path.clone(),
                name: media.name.clone(),
                picture: false,
                sound: false,
                length: media.length.unwrap_or(0),
            });
            if track.kind == TrackKind::Audio || audio_file {
                f.sound = true;
            } else {
                f.picture = true;
            }
            if media.length.is_none() {
                f.length = f.length.max(reach);
            }
        }
    }
    let mut by_path: BTreeMap<String, FileUse> = BTreeMap::new();
    for f in files.values() {
        let merged = by_path.entry(f.path.clone()).or_insert_with(|| FileUse {
            path: f.path.clone(),
            name: f.name.clone(),
            picture: false,
            sound: false,
            length: 0,
        });
        merged.picture |= f.picture;
        merged.sound |= f.sound;
        merged.length = merged.length.max(f.length);
    }
    for f in files.values_mut() {
        if let Some(merged) = by_path.get(&f.path) {
            f.picture = merged.picture;
            f.sound = merged.sound;
            f.length = merged.length;
            f.name = merged.name.clone();
        }
    }
    files
}

/// Build the source slot sequence for both top-level and nested compositions.
#[allow(clippy::too_many_arguments)] // Keep the lane state and omission counters explicit.
fn track_sequence(
    track: &picasso_core::Track,
    files: &BTreeMap<MediaId, FileUse>,
    nested: &BTreeMap<MediaId, NestedUse>,
    minimum_length: u64,
    inactive: bool,
    ordinal: usize,
    skipped: &mut usize,
    retimed: &mut usize,
) -> Obj {
    let data_kind = if track.kind == TrackKind::Video {
        data::PICTURE
    } else {
        data::SOUND
    };
    let mut length = 0u64;
    let mut components = Vec::new();
    for piece in pieces(
        track,
        files,
        nested,
        minimum_length == 0,
        inactive,
        ordinal,
        skipped,
        retimed,
    ) {
        match piece {
            Piece::Gap(n) => {
                length += n;
                components.push(filler(data_kind, n));
            }
            Piece::Dissolve(n) => {
                length = length.saturating_sub(n);
                components.push(transition(data_kind, n));
            }
            Piece::Clip {
                media,
                start,
                length: n,
                retime,
                gain,
            } => {
                let (id, source_slot) = if let Some(f) = files.get(&media) {
                    (
                        f.master_id(),
                        if track.kind == TrackKind::Video {
                            f.picture_slot()
                        } else {
                            f.sound_slot()
                        },
                    )
                } else if let Some(comp) = nested.get(&media) {
                    let Some(slot) = comp.slot(track.kind, ordinal) else {
                        continue;
                    };
                    (comp.id.clone(), slot)
                } else {
                    continue;
                };
                length += n;
                let source = source_clip(
                    data_kind,
                    retime.map_or(n, |r| r.3),
                    start,
                    &id,
                    source_slot,
                );
                components.push(match retime {
                    Some((speed, reverse, freeze, _)) => {
                        retime_video(n, source, speed, reverse, freeze)
                    }
                    None => {
                        if let Some(db) = gain {
                            audio_gain(n, source, db)
                        } else {
                            source
                        }
                    }
                });
            }
        }
    }
    if minimum_length > length {
        components.push(filler(data_kind, minimum_length - length));
        length = minimum_length;
    }
    Obj::new(class::SEQUENCE)
        .with(pid::DATA_DEFINITION, "DataDefinition", data_def(data_kind))
        .data(pid::LENGTH, "Length", i64_of(length))
        .with(pid::COMPONENTS, "Components", Value::Vector(components))
}

/// The meta-dictionary: empty sets of class and type definitions. Every class written is in
/// the AAF baseline, which readers know without it.
fn meta_dictionary() -> Obj {
    // Meta-definitions are found by their identification (pid 0x0005).
    let empty = || Value::Set {
        key_pid: 0x0005,
        items: Vec::new(),
    };
    Obj::new(class::META_DICTIONARY)
        .with(0x0003, "ClassDefinitions", empty())
        .with(0x0004, "TypeDefinitions", empty())
}

/// The timeline of `project` as an AAF file, stamped with the time `now`.
pub fn to_aaf_at(project: &Project, now: Stamp) -> std::io::Result<Written> {
    let rate = (project.fps.num, project.fps.den);
    let files = files_used(project);
    let nested = nested_uses(project);
    let (mut skipped, mut retimed) = (0, 0);
    let mut slots = Vec::new();
    // The timecode slot: the timeline starts at 01:00:00:00.
    let nominal = project.fps.nominal();
    let total = project.duration().max(1);
    let timecode = Obj::new(class::TIMECODE)
        .with(
            pid::DATA_DEFINITION,
            "DataDefinition",
            data_def(data::TIMECODE),
        )
        .data(pid::LENGTH, "Length", i64_of(total))
        .data(pid::TC_START, "Start", i64_of(3600 * nominal))
        .data(
            pid::TC_FPS,
            "FPS",
            u16::try_from(nominal).unwrap_or(30).to_le_bytes().to_vec(),
        )
        .data(pid::TC_DROP, "Drop", vec![0]);
    slots.push(slot(1, "TC1", rate, Some(1), timecode));
    let mut next_slot = 2;
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let mut number = 0;
        // Picture layers belonging to one parent are adjacent and precede the next parent lane.
        // Extra sound lanes of picture parents follow the native explicit sound lanes.
        for track in project.tracks.iter().filter(|t| t.kind == kind).chain(
            project
                .tracks
                .iter()
                .filter(|t| kind == TrackKind::Audio && t.kind == TrackKind::Video),
        ) {
            let cross = track.kind != kind;
            let maximum = track
                .clips
                .iter()
                .filter_map(|c| {
                    nested
                        .get(&c.media)
                        .filter(|n| n.expanded() && n.valid_expanded(c, track))
                        .map(|n| n.count(kind))
                })
                .max()
                .unwrap_or(0);
            let count = if cross { maximum } else { maximum.max(1) };
            for ordinal in 0..count {
                let mut derived;
                let lane = if !cross && ordinal == 0 {
                    track
                } else {
                    derived = track.clone();
                    derived.kind = kind;
                    derived.clips.retain(|c| {
                        nested.get(&c.media).is_some_and(|n| {
                            n.expanded()
                                && n.valid_expanded(c, track)
                                && n.slot(kind, ordinal).is_some()
                        })
                    });
                    if derived.clips.is_empty() {
                        continue;
                    }
                    &derived
                };
                if next_slot > 257 {
                    return Err(std::io::Error::other(
                        "AAF expanded tracks exceed the editor's 256-lane limit",
                    ));
                }
                number += 1;
                let sequence = track_sequence(
                    lane,
                    &files,
                    &nested,
                    0,
                    lane.muted
                        || (kind == TrackKind::Video && !lane.picture)
                        || (kind == TrackKind::Audio && project.any_soloed() && !lane.solo),
                    ordinal,
                    &mut skipped,
                    &mut retimed,
                );
                let name = format!(
                    "{}{number}",
                    if kind == TrackKind::Video { 'V' } else { 'A' }
                );
                slots.push(slot(next_slot, &name, rate, Some(number), sequence));
                next_slot += 1;
            }
        }
    }
    if let Some(markers) = marker_slot(next_slot, rate, &project.markers) {
        slots.push(markers);
    }
    let stamp = format!("{now:?}");
    let comp_id = mob_id(derived_id(&[
        b"composition",
        project.name.as_bytes(),
        project.timeline_name.as_bytes(),
        &project.timeline_id.to_le_bytes(),
        stamp.as_bytes(),
    ]));
    let mut mobs: Vec<(Vec<u8>, Obj)> = Vec::new();
    let composition = mob(
        class::COMPOSITION_MOB,
        &comp_id,
        &project.timeline_name,
        slots,
        now,
    );
    mobs.push((comp_id, composition));
    let mut seen_nested = std::collections::HashSet::new();
    for n in nested.values() {
        if !seen_nested.insert(n.timeline) {
            continue;
        }
        let Some(t) = project.timelines.iter().find(|t| t.id == n.timeline) else {
            continue;
        };
        let mut slots = Vec::new();
        let mut numbers = [0u32; 2];
        for (index, (kind, track_id)) in n.slots.iter().enumerate() {
            let Some(track) = t.tracks.iter().find(|t| t.id == *track_id) else {
                continue;
            };
            let sequence = track_sequence(
                track,
                &files,
                &nested,
                n.length,
                track.muted
                    || (*kind == TrackKind::Video && !track.picture)
                    || (*kind == TrackKind::Audio
                        && t.tracks.iter().any(|t| t.solo)
                        && !track.solo),
                0,
                &mut skipped,
                &mut retimed,
            );
            let number = &mut numbers[usize::from(*kind == TrackKind::Audio)];
            *number += 1;
            slots.push(slot(
                index as u32 + 1,
                &format!(
                    "{}{}",
                    if *kind == TrackKind::Video { 'V' } else { 'A' },
                    number
                ),
                rate,
                Some(*number),
                sequence,
            ));
        }
        if let Some(markers) = marker_slot(slots.len() as u32 + 1, rate, &t.markers) {
            slots.push(markers);
        }
        let obj = mob(class::COMPOSITION_MOB, &n.id, &t.name, slots, now).data(
            0x4408,
            "UsageCode",
            auid(id("0d010102-0101-0800-060e-2b3404010101")),
        );
        mobs.push((n.id.clone(), obj));
    }
    let mut seen_files = std::collections::HashSet::new();
    for f in files.values() {
        if !seen_files.insert(&f.path) {
            continue;
        }
        let [master, file] = media_mobs(project, f, now);
        mobs.push((f.master_id(), master));
        mobs.push((f.file_id(), file));
    }
    let content = Obj::new(class::CONTENT_STORAGE).with(
        pid::MOBS,
        "Mobs",
        Value::Set {
            key_pid: pid::MOB_ID,
            items: mobs,
        },
    );
    let identification = Obj::new(class::IDENTIFICATION)
        .data(
            pid::COMPANY_NAME,
            "CompanyName",
            text("Picasso Suite contributors"),
        )
        .data(pid::PRODUCT_NAME, "ProductName", text("Picasso Suite"))
        .data(
            pid::PRODUCT_VERSION_STRING,
            "ProductVersionString",
            text(env!("CARGO_PKG_VERSION")),
        )
        .data(pid::PRODUCT_ID, "ProductID", auid(PRODUCT_ID))
        .data(pid::DATE, "Date", now.bytes())
        .data(pid::PLATFORM, "Platform", text("Picasso Suite"))
        .data(
            pid::GENERATION_AUID,
            "GenerationAUID",
            auid(derived_id(&[b"generation", stamp.as_bytes()])),
        );
    let header = Obj::new(class::HEADER)
        .data(
            pid::BYTE_ORDER,
            "ByteOrder",
            0x4949i16.to_le_bytes().to_vec(),
        )
        .data(pid::LAST_MODIFIED, "LastModified", now.bytes())
        .data(pid::VERSION, "Version", vec![1, 1])
        .data(
            pid::OBJECT_MODEL_VERSION,
            "ObjectModelVersion",
            1u32.to_le_bytes().to_vec(),
        )
        .data(
            pid::OPERATIONAL_PATTERN,
            "OperationalPattern",
            auid(EDIT_PROTOCOL),
        )
        .with(pid::CONTENT, "Content", Value::Strong(Box::new(content)))
        .with(
            pid::DICTIONARY,
            "Dictionary",
            Value::Strong(Box::new(dictionary())),
        )
        .with(
            pid::IDENTIFICATION_LIST,
            "IdentificationList",
            Value::Vector(vec![identification]),
        );
    let root = Obj::new(ROOT_CLSID)
        .with(
            pid::META_DICTIONARY,
            "MetaDictionary",
            Value::Strong(Box::new(meta_dictionary())),
        )
        .with(pid::HEADER, "Header", Value::Strong(Box::new(header)));

    let mut cf = CompoundFile::create_with_version(cfb::Version::V4, Cursor::new(Vec::new()))?;
    write_obj(&mut cf, "/", &root)?;
    write_stream(&mut cf, "/referenced properties", &referenced_properties())?;
    cf.flush()?;
    Ok(Written {
        bytes: cf.into_inner().into_inner(),
        skipped,
        retimed,
    })
}

/// Files whose picture clips may have embedded audio, in the active timeline and its reachable
/// compound timelines only. The caller probes the actual local file to distinguish audio from
/// silent video; a file name or container extension is never evidence of a sound stream.
pub fn embedded_audio_candidates(project: &Project) -> Vec<MediaId> {
    let mut ids = std::collections::BTreeSet::new();
    let mut seen = std::collections::HashSet::new();
    fn walk(
        p: &Project,
        tracks: &[picasso_core::Track],
        ids: &mut std::collections::BTreeSet<MediaId>,
        seen: &mut std::collections::HashSet<u64>,
    ) {
        for c in tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video && !t.muted)
            .flat_map(|t| &t.clips)
            .filter(|c| c.enabled && c.sound && !c.freeze)
        {
            match p.media(c.media).map(|m| &m.source) {
                Some(MediaSource::Video { .. }) => {
                    ids.insert(c.media);
                }
                Some(MediaSource::Compound { timeline, .. }) if seen.insert(*timeline) => {
                    if let Some(t) = p.timelines.iter().find(|t| t.id == *timeline) {
                        walk(p, &t.tracks, ids, seen)
                    }
                }
                _ => {}
            }
        }
    }
    walk(project, &project.tracks, &mut ids, &mut seen);
    ids.into_iter().collect()
}
/// Author discrete sound references for video media that the caller has independently verified
/// contain audio. A verified silent source is picture-only. The supplied native project is never
/// edited, and unknown/offline sources do not gain fabricated audio references.
pub fn to_aaf_with_embedded_audio(
    project: &Project,
    audible: &std::collections::HashSet<MediaId>,
    silent: &std::collections::HashSet<MediaId>,
) -> std::io::Result<Written> {
    let mut projection = project.clone();
    let mut next_track = projection
        .tracks
        .iter()
        .chain(projection.timelines.iter().flat_map(|t| &t.tracks))
        .map(|t| t.id.0)
        .max()
        .unwrap_or(0);
    fn explicit(
        tracks: &mut Vec<picasso_core::Track>,
        audible: &std::collections::HashSet<MediaId>,
        silent: &std::collections::HashSet<MediaId>,
        next: &mut u64,
    ) -> std::io::Result<()> {
        let mut extra = Vec::new();
        for t in tracks.iter_mut().filter(|t| t.kind == TrackKind::Video) {
            let mut audio = t.clone();
            audio.kind = TrackKind::Audio;
            audio.clips.clear();
            for c in &mut t.clips {
                if c.sound && (audible.contains(&c.media) || silent.contains(&c.media)) {
                    c.sound = false;
                    if audible.contains(&c.media) && !t.muted && c.enabled && !c.freeze {
                        let mut sound = c.clone();
                        sound.sound = true;
                        audio.clips.push(sound);
                    }
                }
            }
            if !audio.clips.is_empty() {
                *next = next
                    .checked_add(1)
                    .ok_or_else(|| std::io::Error::other("AAF track id overflow"))?;
                audio.id = picasso_core::TrackId(*next);
                audio.name = format!("{} embedded sound", t.name);
                extra.push(audio);
            }
        }
        tracks.extend(extra);
        Ok(())
    }
    explicit(&mut projection.tracks, audible, silent, &mut next_track)?;
    for t in &mut projection.timelines {
        explicit(&mut t.tracks, audible, silent, &mut next_track)?;
    }
    to_aaf_at(&projection, Stamp::now())
}

/// The timeline of `project` as an AAF file.
pub fn to_aaf(project: &Project) -> std::io::Result<Written> {
    to_aaf_at(project, Stamp::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, Outcome, Transition, TransitionKind};
    use std::io::Read;

    fn project() -> Project {
        let mut p = Project::new("aaf test");
        let v1 = p.tracks[0].id;
        let Ok(Outcome::Track(a1)) = (Command::AddTrack {
            kind: TrackKind::Audio,
        })
        .apply(&mut p) else {
            panic!("track");
        };
        let mut add = |name: &str, source: MediaSource, track, start, source_in| {
            let Ok(Outcome::Media(m)) = (Command::AddMedia {
                name: name.into(),
                source,
                length: Some(240),
                default_duration: 48,
            })
            .apply(&mut p) else {
                panic!("media");
            };
            let Ok(Outcome::Clip(c)) = (Command::AddClip {
                track,
                media: m,
                start,
                duration: Some(48),
                with_sound: false,
            })
            .apply(&mut p) else {
                panic!("clip");
            };
            Command::SlipClip { clip: c, source_in }.apply(&mut p).ok();
        };
        add(
            "a",
            MediaSource::Video {
                path: r"C:\Media\a.mov".into(),
            },
            v1,
            0,
            24,
        );
        add(
            "b",
            MediaSource::Video {
                path: "/media/b.mov".into(),
            },
            v1,
            48,
            24,
        );
        add(
            "music",
            MediaSource::Audio {
                path: "/media/m.wav".into(),
            },
            a1,
            12,
            0,
        );
        // The sound of video "a" on A1 too: its file gives picture and sound.
        let a = p.tracks[0].clips[0].media;
        Command::AddClip {
            track: a1,
            media: a,
            start: 60,
            duration: Some(24),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}"));
        p.tracks[0].clips[1].transition = Some(Transition {
            kind: TransitionKind::CrossDissolve,
            frames: 12,
            settings: Default::default(),
        });
        p
    }

    fn stamp() -> Stamp {
        Stamp::from_unix(1_798_000_000)
    }

    fn open(bytes: Vec<u8>) -> CompoundFile<Cursor<Vec<u8>>> {
        CompoundFile::open(Cursor::new(bytes)).unwrap_or_else(|e| panic!("{e}"))
    }

    fn stream(cf: &mut CompoundFile<Cursor<Vec<u8>>>, path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        cf.open_stream(path)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .read_to_end(&mut out)
            .unwrap_or_else(|e| panic!("{e}"));
        out
    }

    #[test]
    fn the_file_is_a_compound_file_of_aaf_objects() {
        let w = to_aaf_at(&project(), stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((w.skipped, w.retimed), (0, 0));
        let mut cf = open(w.bytes);
        assert_eq!(cf.root_entry().clsid(), &ROOT_CLSID);
        let header = cf.entry("/Header-2").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(header.clsid(), &class::HEADER);
        // The root's properties name the two storages it holds.
        let props = stream(&mut cf, "/properties");
        assert_eq!(&props[..4], &[0x4c, 0x20, 2, 0]);
        // A composition, and a master and a file mob for each of the three files.
        let index = stream(&mut cf, "/Header-2/Content-3b03/Mobs-1901 index");
        assert_eq!(
            u32::from_le_bytes([index[0], index[1], index[2], index[3]]),
            7
        );
        assert_eq!(&index[12..15], &[0x01, 0x44, 32]);
        let refs = stream(&mut cf, "/referenced properties");
        assert_eq!(refs, referenced_properties());
        // Long collection names are shortened as compound files need.
        assert!(cf.is_storage("/Header-2/Identifi-ionList-3b06{0}"));
        assert!(cf.is_storage("/Header-2/Dictionary-3b04/Operatio-nitions-2603{0}"));
    }

    #[test]
    fn a_dissolve_borrows_frames_from_both_clips() {
        let p = project();
        let files = files_used(&p);
        let (mut skipped, mut retimed) = (0, 0);
        let got: Vec<String> = pieces(
            &p.tracks[0],
            &files,
            &BTreeMap::new(),
            true,
            false,
            0,
            &mut skipped,
            &mut retimed,
        )
        .iter()
        .map(|piece| match piece {
            Piece::Clip { start, length, .. } => format!("clip {start}+{length}"),
            Piece::Gap(n) => format!("gap {n}"),
            Piece::Dissolve(n) => format!("dissolve {n}"),
        })
        .collect();
        // 48 + 6 frames of the first clip, a 12-frame dissolve, then the second from 6 frames
        // earlier: 54 + 54 - 12 is still 96 frames of timeline.
        assert_eq!(got, ["clip 24+54", "dissolve 12", "clip 18+54"]);
    }

    #[test]
    fn disabled_picture_and_silent_audio_are_explicit_gaps_and_nonstandard_transition_is_omitted() {
        let mut p = project();
        let v = p
            .tracks
            .iter()
            .position(|t| t.kind == TrackKind::Video)
            .unwrap();
        let a = p
            .tracks
            .iter()
            .position(|t| t.kind == TrackKind::Audio)
            .unwrap();
        p.tracks[v].clips[1].transition.as_mut().unwrap().kind =
            picasso_core::TransitionKind::Glitch;
        p.tracks[a].clips[0].sound = false;
        p.tracks[a].clips[1].audio.gain_db = -6.0206;
        let w = to_aaf_at(&p, stamp()).unwrap();
        assert_eq!(w.skipped, 2);
        let t = read_aaf(&w.bytes, p.fps).unwrap();
        let picture = &t
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap()
            .clips;
        let sound = &t
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .clips;
        assert_eq!(picture[1].record, 48);
        assert_eq!(picture[1].transition, None);
        assert_eq!(sound.len(), 1);
        assert_eq!(sound[0].record, 60);
        assert!((sound[0].audio_gain_db.unwrap() + 6.0206).abs() < 0.0001);
        p.tracks[v].clips[0].enabled = false;
        let w = to_aaf_at(&p, stamp()).unwrap();
        let t = read_aaf(&w.bytes, p.fps).unwrap();
        let picture = &t
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap()
            .clips;
        assert_eq!(picture.len(), 1);
        assert_eq!(picture[0].record, 48);
        if let Ok(path) = std::env::var("PICASSO_AAF_GAIN_UNIT_SAMPLE") {
            std::fs::write(path, &w.bytes).unwrap();
        }
    }

    #[test]
    fn names_and_ids() {
        assert_eq!(storage_name("Mobs", 0x1901, true), "Mobs-1901");
        assert_eq!(
            storage_name("ContainerDefinitions", 0x2608, true),
            "Containe-nitions-2608"
        );
        assert_eq!(
            storage_name("EssenceDescription", 0x4701, false),
            "EssenceDescription-4701"
        );
        assert_eq!(derived_id(&[b"a"]), derived_id(&[b"a"]));
        assert_ne!(derived_id(&[b"a"]), derived_id(&[b"b"]));
        assert_eq!(
            Stamp::from_unix(0),
            Stamp {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0
            }
        );
        assert_eq!(
            Stamp::from_unix(1_798_000_000),
            Stamp {
                year: 2026,
                month: 12,
                day: 23,
                hour: 4,
                minute: 26,
                second: 40
            }
        );
        assert_eq!(text("ab"), [b'a', 0, b'b', 0, 0, 0]);
    }

    /// Writes the test timeline to `PICASSO_AAF_SAMPLE`, for checking with other readers.
    #[test]
    fn sample_for_other_readers() {
        if let Ok(path) = std::env::var("PICASSO_AAF_SAMPLE") {
            let mut p = project();
            p.markers.push(picasso_core::Marker {
                frame: 15,
                name: "Exported marker".into(),
                color: 0,
            });
            let w = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
            std::fs::write(path, w.bytes).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn written_video_time_warps_round_trip_using_standard_operations() {
        let mut p = project();
        let media = p.tracks[0].clips[0].media;
        let track = p.tracks[0].id;
        let result = Command::AddClip {
            track,
            media,
            start: 96,
            duration: Some(48),
            with_sound: false,
        }
        .apply(&mut p);
        assert!(result.is_ok());
        let clips = &mut p.tracks[0].clips;
        clips[0].speed = 2.0;
        clips[1].reverse = true;
        clips[1].transition = None;
        clips[2].freeze = true;
        clips[2].source_in = 30;
        let w = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(w.retimed, 0);
        let t = read_aaf(&w.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        let video = &t.tracks[0].clips;
        assert_eq!(video.len(), 3);
        assert_eq!(
            (
                video[0].record,
                video[0].duration,
                video[0].source_in,
                video[0].speed
            ),
            (0, 48, 24, 2.0)
        );
        assert!(video[1].reverse);
        assert!(video[2].freeze);
        assert_eq!(video[2].source_in, 30);
        if let Ok(path) = std::env::var("PICASSO_AAF_RETIME_SAMPLE") {
            std::fs::write(path, w.bytes).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn nested_picture_slot_is_written_as_a_composition_and_read_back() {
        let mut p = project();
        let media = p.tracks[0].clips[0].media;
        let inner = picasso_core::ImportedClip {
            media,
            name: "inner".into(),
            start: 4,
            source_in: 9,
            duration: 20,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only: false,
            audio_gain_db: None,
            transition: None,
        };
        let Outcome::Media(compound) = (Command::ImportCompound {
            name: "Nested shot".into(),
            tracks: vec![picasso_core::ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![inner],
            }],
            markers: vec![picasso_core::Marker {
                frame: 12,
                name: "Inner note".into(),
                color: 2,
            }],
            length: 40,
        })
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}")) else {
            panic!("compound")
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(c) = (Command::AddClip {
            track,
            media: compound,
            start: 120,
            duration: Some(20),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}")) else {
            panic!("clip")
        };
        Command::SlipClip {
            clip: c,
            source_in: 5,
        }
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}"));
        let written = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(written.skipped, 0);
        let read = read_aaf(&written.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read.skipped, 0);
        let outer = &read.tracks[0].clips[2];
        assert_eq!(
            (
                outer.record,
                outer.source_in,
                outer.duration,
                outer.available
            ),
            (120, 5, 20, Some(40))
        );
        let picasso_core::otio::OtioMedia::Nested(nested) = &outer.media else {
            panic!("nested composition")
        };
        assert_eq!(nested.markers[0].name, "Inner note");
        assert_eq!(
            (
                nested.tracks[0].clips[0].record,
                nested.tracks[0].clips[0].source_in
            ),
            (4, 9)
        );
        if let Ok(path) = std::env::var("PICASSO_AAF_NESTED_SAMPLE") {
            std::fs::write(path, written.bytes).unwrap_or_else(|e| panic!("{e}"));
        }
        p.tracks[0].clips[2].reverse = true;
        p.tracks[0].clips[2].speed = 1.5;
        let retimed = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(retimed.skipped, 0);
        let read = read_aaf(&retimed.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        let outer = &read.tracks[0].clips[2];
        assert_eq!(
            (outer.speed, outer.reverse, outer.source_in, outer.duration),
            (1.5, true, 5, 20)
        );
        assert!(matches!(
            outer.media,
            picasso_core::otio::OtioMedia::Nested(_)
        ));
        if let Ok(path) = std::env::var("PICASSO_AAF_RETIMED_NESTED_SAMPLE") {
            std::fs::write(path, retimed.bytes).unwrap_or_else(|e| panic!("{e}"));
        }
        p.tracks[0].clips[2].reverse = false;
        p.tracks[0].clips[2].freeze = true;
        let freeze = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
        let frozen = read_aaf(&freeze.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        assert!(frozen.tracks[0].clips[2].freeze);
    }

    #[test]
    fn nested_audio_slot_and_custom_marker_color_survive_aaf_export() {
        let mut p = Project::start("audio aaf");
        let Outcome::Media(src) = (Command::AddMedia {
            name: "sound".into(),
            source: MediaSource::Audio {
                path: "/media/sound.wav".into(),
            },
            length: Some(100),
            default_duration: 20,
        })
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}")) else {
            panic!()
        };
        let inner = picasso_core::ImportedClip {
            media: src,
            name: "inside".into(),
            start: 4,
            source_in: 7,
            duration: 20,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only: false,
            audio_gain_db: None,
            transition: None,
        };
        let Outcome::Media(compound) = (Command::ImportCompound {
            name: "Nested sound".into(),
            tracks: vec![picasso_core::ImportedTrack {
                kind: TrackKind::Audio,
                muted: false,
                clips: vec![inner],
            }],
            markers: vec![picasso_core::Marker {
                frame: 12,
                name: "audio note".into(),
                color: 7,
            }],
            length: 40,
        })
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}")) else {
            panic!()
        };
        let a = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id)
            .unwrap_or_else(|| panic!());
        let Outcome::Clip(c) = (Command::AddClip {
            track: a,
            media: compound,
            start: 10,
            duration: Some(18),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}")) else {
            panic!()
        };
        Command::SlipClip {
            clip: c,
            source_in: 5,
        }
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}"));
        let written = to_aaf_at(&p, stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(written.skipped, 0);
        let read = read_aaf(&written.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read.skipped, 0);
        let outer = &read
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap_or_else(|| panic!())
            .clips[0];
        assert_eq!(
            (
                outer.record,
                outer.source_in,
                outer.duration,
                outer.available
            ),
            (10, 5, 18, Some(40))
        );
        let picasso_core::otio::OtioMedia::Nested(nested) = &outer.media else {
            panic!()
        };
        assert_eq!(nested.tracks[0].kind, TrackKind::Audio);
        assert_eq!(nested.markers[0].color, 7);
        assert_eq!(
            (
                nested.tracks[0].clips[0].record,
                nested.tracks[0].clips[0].source_in
            ),
            (4, 7)
        );
        if let Ok(path) = std::env::var("PICASSO_AAF_AUDIO_NESTED_SAMPLE") {
            std::fs::write(path, written.bytes).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn mixed_still_picture_and_separate_sound_use_distinct_aligned_aaf_slots() {
        let mut p = Project::start("mixed aaf");
        let add = |p: &mut Project, name: &str, source: MediaSource| {
            let Outcome::Media(id) = (Command::AddMedia {
                name: name.into(),
                source,
                length: Some(100),
                default_duration: 20,
            })
            .apply(p)
            .unwrap() else {
                panic!()
            };
            id
        };
        let picture = add(
            &mut p,
            "still",
            MediaSource::Image {
                path: "/media/still.png".into(),
            },
        );
        let sound = add(
            &mut p,
            "sound",
            MediaSource::Audio {
                path: "/media/voice.wav".into(),
            },
        );
        let imported = |media, start, source_in, duration| picasso_core::ImportedClip {
            media,
            name: "inside".into(),
            start,
            source_in,
            duration,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only: false,
            audio_gain_db: None,
            transition: None,
        };
        let Outcome::Media(compound) = (Command::ImportCompound {
            name: "Mixed edit".into(),
            tracks: vec![
                picasso_core::ImportedTrack {
                    kind: TrackKind::Video,
                    muted: false,
                    clips: vec![imported(picture, 0, 0, 30)],
                },
                picasso_core::ImportedTrack {
                    kind: TrackKind::Audio,
                    muted: false,
                    clips: vec![imported(sound, 4, 7, 20)],
                },
            ],
            markers: vec![],
            length: 40,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(outer) = (Command::AddClip {
            track,
            media: compound,
            start: 10,
            duration: Some(18),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        Command::SlipClip {
            clip: outer,
            source_in: 5,
        }
        .apply(&mut p)
        .unwrap();
        let written = to_aaf_at(&p, stamp()).unwrap();
        assert_eq!((written.skipped, written.retimed), (0, 0));
        let read = read_aaf(&written.bytes, p.fps).unwrap();
        assert_eq!(read.skipped, 0);
        let clips: Vec<_> = read
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (t.kind, c)))
            .collect();
        assert_eq!(clips.len(), 2);
        for (kind, outer) in clips {
            assert_eq!(
                (
                    outer.record,
                    outer.source_in,
                    outer.duration,
                    outer.available
                ),
                (10, 5, 18, Some(40))
            );
            let picasso_core::otio::OtioMedia::Nested(nested) = &outer.media else {
                panic!()
            };
            assert_eq!(nested.tracks.len(), 1);
            assert_eq!(nested.tracks[0].kind, kind);
            let leaf = &nested.tracks[0].clips[0];
            if kind == TrackKind::Audio {
                assert_eq!((leaf.record, leaf.source_in, leaf.duration), (4, 7, 20));
            } else {
                assert_eq!((leaf.record, leaf.source_in, leaf.duration), (0, 0, 30));
            }
        }
        if let Ok(path) = std::env::var("PICASSO_AAF_MIXED_NESTED_SAMPLE") {
            std::fs::write(path, written.bytes).unwrap();
        }
    }

    #[test]
    fn multilayer_motion_and_verified_embedded_sound_are_real_aligned_source_slots() {
        let mut p = Project::start("multilayer motion");
        let add = |p: &mut Project, name: &str, source: MediaSource| {
            let Outcome::Media(id) = (Command::AddMedia {
                name: name.into(),
                source,
                length: Some(100),
                default_duration: 20,
            })
            .apply(p)
            .unwrap() else {
                panic!()
            };
            id
        };
        // Two pool aliases of the same file must share a single actual MasterMob/file Mob.
        let motion = add(
            &mut p,
            "motion",
            MediaSource::Video {
                path: "/media/motion.mov".into(),
            },
        );
        let alias = add(
            &mut p,
            "motion alias",
            MediaSource::Video {
                path: "/media/motion.mov".into(),
            },
        );
        let voice = add(
            &mut p,
            "voice",
            MediaSource::Audio {
                path: "/media/voice.wav".into(),
            },
        );
        let edit = |media, start, source_in, duration, picture_only| picasso_core::ImportedClip {
            media,
            name: "inner".into(),
            start,
            source_in,
            duration,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only,
            audio_gain_db: None,
            transition: None,
        };
        let Outcome::Media(compound) = (Command::ImportCompound {
            name: "Motion layers".into(),
            tracks: vec![
                picasso_core::ImportedTrack {
                    kind: TrackKind::Video,
                    muted: false,
                    clips: vec![edit(motion, 0, 3, 30, false)],
                },
                picasso_core::ImportedTrack {
                    kind: TrackKind::Video,
                    muted: false,
                    clips: vec![edit(alias, 12, 4, 12, true)],
                },
                picasso_core::ImportedTrack {
                    kind: TrackKind::Audio,
                    muted: false,
                    clips: vec![edit(voice, 4, 7, 20, false)],
                },
            ],
            markers: vec![],
            length: 40,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(outer) = (Command::AddClip {
            track,
            media: compound,
            start: 10,
            duration: Some(18),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        Command::SlipClip {
            clip: outer,
            source_in: 5,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(embedded_audio_candidates(&p), vec![motion]);
        let unverified = to_aaf_at(&p, stamp()).unwrap();
        assert!(unverified.skipped > 0);
        let snapshot = p.clone();
        let result =
            to_aaf_with_embedded_audio(&p, &[motion].into_iter().collect(), &Default::default())
                .unwrap();
        assert_eq!(p, snapshot);
        assert_eq!((result.skipped, result.retimed), (0, 0));
        let read = read_aaf(&result.bytes, p.fps).unwrap();
        assert_eq!(read.skipped, 0);
        let mut places = Vec::new();
        for (kind, c) in read
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (t.kind, c)))
        {
            assert_eq!(
                (c.record, c.source_in, c.duration, c.available),
                (10, 5, 18, Some(40))
            );
            assert_eq!(c.picture_only, kind == TrackKind::Video);
            let picasso_core::otio::OtioMedia::Nested(nested) = &c.media else {
                panic!()
            };
            assert_eq!(nested.tracks.len(), 1);
            assert_eq!(nested.tracks[0].kind, kind);
            let leaf = &nested.tracks[0].clips[0];
            assert_eq!(leaf.picture_only, kind == TrackKind::Video);
            places.push((kind, leaf.record, leaf.source_in, leaf.duration));
        }
        assert_eq!(
            places,
            [
                (TrackKind::Video, 0, 3, 30),
                (TrackKind::Video, 12, 4, 12),
                (TrackKind::Audio, 4, 7, 20),
                (TrackKind::Audio, 0, 3, 30)
            ]
        );
        if let Ok(path) = std::env::var("PICASSO_AAF_MULTILAYER_SAMPLE") {
            std::fs::write(path, result.bytes).unwrap();
        }
    }

    #[test]
    fn unsupported_audio_timewarp_is_explicit_gap_and_preserves_following_edit() {
        let mut p = Project::start("audio timewarp");
        let Outcome::Media(media) = (Command::AddMedia {
            name: "sound".into(),
            source: MediaSource::Audio {
                path: "/media/sound.wav".into(),
            },
            length: Some(100),
            default_duration: 20,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Outcome::Clip(first) = (Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(20),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        Command::SetClipSpeed {
            clip: first,
            speed: 2.0,
        }
        .apply(&mut p)
        .unwrap();
        Command::AddClip {
            track,
            media,
            start: 20,
            duration: Some(20),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let written = to_aaf_at(&p, stamp()).unwrap();
        assert_eq!(written.retimed, 1);
        let read = read_aaf(&written.bytes, p.fps).unwrap();
        let audio = read
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap();
        assert_eq!(audio.clips.len(), 1);
        assert_eq!((audio.clips[0].record, audio.clips[0].duration), (20, 20));
    }

    #[test]
    fn generated_media_is_left_out() {
        let w = to_aaf_at(&Project::demo(), stamp()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(w.skipped, 3);
    }
}
