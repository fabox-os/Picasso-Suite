//! Bounded, local-only IMF CPL input. This checks package paths before FFmpeg sees them;
//! it is deliberately not a SMPTE conformance validator or an IMF authoring tool.
use quick_xml::{Reader, events::Event};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) const PROBE_BYTES: usize = 1 << 20;
const MAX_XML: u64 = 4 << 20;
const MAX_ELEMENTS: usize = 100_000;
const MAX_ASSETS: usize = 1024;
const MAX_RESOURCES: usize = 4096;
const MAX_RESOURCE_UNITS: u64 = 192_000 * 24 * 60 * 60;

fn prefix(path: &Path) -> bool {
    if path.to_str().and_then(crate::refuse_path).is_some() || !path.is_file() {
        return false;
    }
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    file.take(PROBE_BYTES as u64)
        .read_to_end(&mut bytes)
        .is_ok()
        && bytes
            .windows(b"<CompositionPlaylist".len())
            .any(|w| w == b"<CompositionPlaylist")
}
/// A candidate CPL, including one renamed to a different extension. This mirrors FFmpeg's
/// probe token so a renamed untrusted XML file cannot bypass package validation.
pub fn is_imf_cpl(path: &Path) -> bool {
    prefix(path)
}

#[derive(Default)]
struct Node {
    name: String,
    namespace: Option<String>,
    text: String,
    children: Vec<Node>,
}
impl Node {
    fn one(&self, name: &str) -> Result<&Node, String> {
        let mut found = self.children.iter().filter(|n| n.name == name);
        let n = found.next().ok_or_else(|| format!("missing {name}"))?;
        if found.next().is_some() {
            return Err(format!("duplicate {name}"));
        }
        Ok(n)
    }
    fn leaf(&self) -> Result<&str, String> {
        if !self.children.is_empty() || self.text.trim() != self.text || self.text.is_empty() {
            return Err(format!("invalid {} value", self.name));
        }
        Ok(&self.text)
    }
    fn collect<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        if self.name == name {
            out.push(self)
        }
        for n in &self.children {
            n.collect(name, out)
        }
    }
}
fn read_xml(path: &Path) -> Result<Node, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_XML + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_XML {
        return Err("XML exceeds 4 MiB".into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "only UTF-8 IMF XML is supported")?;
    // Reject non-UTF-8 declarations and DTD before libxml2 parses the original document.
    let mut reader = Reader::from_str(text);
    let mut stack = vec![Node::default()];
    let mut count = 0;
    let make = |e: &quick_xml::events::BytesStart| -> Result<Node, String> {
        let mut node = Node {
            name: std::str::from_utf8(e.local_name().as_ref())
                .map_err(|_| "invalid XML name")?
                .to_ascii_lowercase(),
            ..Node::default()
        };
        for a in e.attributes() {
            let a = a.map_err(|e| e.to_string())?;
            if a.key.as_ref() == b"xmlns" {
                node.namespace = Some(
                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| e.to_string())?
                        .into_owned(),
                )
            }
        }
        Ok(node)
    };
    loop {
        let event = reader.read_event().map_err(|e| e.to_string())?;
        if matches!(event, Event::Start(_) | Event::Empty(_)) {
            count += 1;
            if count > MAX_ELEMENTS {
                return Err("too many IMF XML elements".into());
            }
        }
        match event {
            Event::Start(e) => {
                stack.push(make(&e)?);
                if stack.len() > 64 {
                    return Err("IMF XML nesting is too deep".into());
                }
            }
            Event::Empty(e) => stack
                .last_mut()
                .ok_or("invalid XML")?
                .children
                .push(make(&e)?),
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err("invalid XML ending".into());
                }
                let n = stack.pop().ok_or("invalid XML")?;
                stack.last_mut().ok_or("invalid XML")?.children.push(n);
            }
            Event::Text(t) => {
                let v = t.decode().map_err(|e| e.to_string())?;
                stack.last_mut().ok_or("invalid XML")?.text.push_str(&v);
            }
            Event::GeneralRef(_) | Event::CData(_) | Event::DocType(_) | Event::PI(_) => {
                return Err(
                    "IMF XML entities, CDATA, DTDs or processing instructions are not accepted"
                        .into(),
                );
            }
            Event::Decl(d) => {
                if let Some(enc) = d.encoding() {
                    if !enc
                        .map_err(|e| e.to_string())?
                        .eq_ignore_ascii_case(b"utf-8")
                    {
                        return Err("only UTF-8 IMF XML is supported".into());
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 || stack[0].children.len() != 1 || !stack[0].text.trim().is_empty() {
        return Err("IMF XML must have one complete root element".into());
    }
    Ok(stack.remove(0).children.remove(0))
}
fn uuid(v: &str) -> Result<String, String> {
    let x = v
        .strip_prefix("urn:uuid:")
        .ok_or("IMF asset ID is not a UUID URN")?;
    if x.len() != 36
        || x.bytes().enumerate().any(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b != b'-'
            } else {
                !b.is_ascii_hexdigit()
            }
        })
    {
        return Err("invalid IMF asset UUID".into());
    }
    Ok(x.to_ascii_lowercase())
}
fn safe_file(root: &Path, raw: &str) -> Result<PathBuf, String> {
    if raw.len() > 1024 || raw.is_empty() {
        return Err("invalid IMF asset path".into());
    }
    let mut file = root.to_path_buf();
    for component in raw.split('/') {
        // No URI escapes, drive prefixes, UNC, traversal, backslashes, empty components or
        // Windows alternate streams. The restricted portable name set is intentional.
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with(['.', ' '])
            || !component
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b' '))
        {
            return Err("IMF asset path is not a safe relative package path".into());
        }
        file.push(component);
        let metadata =
            fs::symlink_metadata(&file).map_err(|_| format!("missing IMF asset {raw}"))?;
        if metadata.file_type().is_symlink() {
            return Err("IMF package symlinks are not accepted".into());
        }
    }
    let canonical = fs::canonicalize(&file).map_err(|e| e.to_string())?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return Err("IMF asset is outside the package or not a regular file".into());
    }
    Ok(canonical)
}
fn validate_resource_numbers(cpl: &Node) -> Result<(), String> {
    let mut rates = Vec::new();
    cpl.collect("editrate", &mut rates);
    for rate in rates {
        let nums: Vec<_> = rate
            .leaf()?
            .split_ascii_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid IMF edit rate")?;
        let [n, d] = nums.as_slice() else {
            return Err("invalid IMF edit rate".into());
        };
        if *n == 0 || *d == 0 || *n > 1_000_000 || *d > 1_000_000 || *n < *d || *n > 192_000 * d {
            return Err("IMF edit rate outside supported bounds".into());
        }
    }
    let mut resources = Vec::new();
    cpl.collect("resource", &mut resources);
    if resources.len() > MAX_RESOURCES {
        return Err("Too many IMF resources".into());
    }
    let mut total = 0u64;
    for resource in resources {
        let number = |name: &str| -> Result<Option<u64>, String> {
            let mut fields = resource.children.iter().filter(|n| n.name == name);
            let Some(n) = fields.next() else {
                return Ok(None);
            };
            if fields.next().is_some() {
                return Err(format!("duplicate IMF {name}"));
            }
            let v = n
                .leaf()?
                .parse::<u64>()
                .map_err(|_| format!("invalid IMF {name}"))?;
            if v > MAX_RESOURCE_UNITS {
                return Err(format!("IMF {name} exceeds safe duration bound"));
            }
            Ok(Some(v))
        };
        let intrinsic = number("intrinsicduration")?;
        let entry = number("entrypoint")?.unwrap_or(0);
        let source = number("sourceduration")?.or(intrinsic.map(|d| d.saturating_sub(entry)));
        let repeat = number("repeatcount")?.unwrap_or(1);
        if repeat == 0 || repeat > 10_000 || intrinsic.is_some_and(|d| entry > d) {
            return Err("Invalid IMF resource extent".into());
        }
        if let Some(duration) = source {
            let end = entry
                .checked_add(duration)
                .ok_or("IMF resource duration overflow")?;
            if duration == 0 || end > MAX_RESOURCE_UNITS || intrinsic.is_some_and(|d| end > d) {
                return Err("Invalid IMF resource source extent".into());
            }
            let extent = duration
                .checked_mul(repeat)
                .filter(|n| *n <= MAX_RESOURCE_UNITS)
                .ok_or("IMF resource repeat extent exceeds bounds")?;
            total = total
                .checked_add(extent)
                .filter(|n| *n <= MAX_RESOURCE_UNITS * 16)
                .ok_or("IMF total resource extent exceeds bounds")?;
        }
    }
    Ok(())
}
/// Validate the entire single-volume ASSETMAP and resolve every track resource to a contained
/// MXF file. Unreferenced package assets are checked too, because FFmpeg parses all locators.
pub fn validate_imf_cpl(path: &Path) -> Result<PathBuf, String> {
    if let Some(why) = path.to_str().and_then(crate::refuse_path) {
        return Err(why);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for ancestor in parent.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        if fs::symlink_metadata(ancestor)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err("IMF package directory symlink is not accepted".into());
        }
    }
    let root = fs::canonicalize(parent).map_err(|e| e.to_string())?;
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid IMF CPL file name")?;
    let cpl_path = safe_file(&root, fname)?;
    let map_path = safe_file(&root, "ASSETMAP.xml")?;
    let cpl = read_xml(&cpl_path)?;
    if cpl.name != "compositionplaylist"
        || !cpl
            .namespace
            .as_deref()
            .is_some_and(|s| s.starts_with("http://www.smpte-ra.org/schemas/2067-3/"))
    {
        return Err("not a supported SMPTE IMF Composition Playlist".into());
    }
    cpl.one("contenttitle")?;
    let cpl_id = uuid(cpl.one("id")?.leaf()?)?;
    validate_resource_numbers(&cpl)?;
    let map = read_xml(&map_path)?;
    if map.name != "assetmap"
        || map.namespace.as_deref() != Some("http://www.smpte-ra.org/schemas/429-9/2007/AM")
    {
        return Err("not a supported IMF ASSETMAP".into());
    }
    if map.one("volumecount")?.leaf()? != "1" {
        return Err("multi-volume IMF packages are not supported".into());
    }
    let list = map.one("assetlist")?;
    if list.children.len() > MAX_ASSETS {
        return Err("Too many IMF assets".into());
    }
    let mut declared = HashMap::new();
    let mut paths = HashSet::new();
    let mut all_paths = Vec::new();
    map.collect("path", &mut all_paths);
    for asset in &list.children {
        if asset.name != "asset" {
            return Err("unknown ASSETMAP asset entry".into());
        }
        let id = uuid(asset.one("id")?.leaf()?)?;
        let chunks = asset.one("chunklist")?;
        if chunks.children.len() != 1 {
            return Err("multi-chunk IMF assets are unsupported".into());
        }
        let chunk = chunks.one("chunk")?;
        let raw = chunk.one("path")?.leaf()?;
        let resolved = safe_file(&root, raw)?;
        let mut names = HashSet::new();
        for field in &chunk.children {
            if !names.insert(&field.name) {
                return Err("Duplicate IMF chunk field".into());
            }
            match field.name.as_str() {
                "path" => {}
                "length" => {
                    let length = field
                        .leaf()?
                        .parse::<u64>()
                        .map_err(|_| "invalid IMF asset length")?;
                    if length == 0
                        || length != fs::metadata(&resolved).map_err(|e| e.to_string())?.len()
                    {
                        return Err("IMF asset declared length does not match local file".into());
                    }
                }
                "volumeindex" if field.leaf()? == "1" => {}
                "offset" if field.leaf()? == "0" => {}
                _ => return Err("unsupported IMF asset chunk location".into()),
            }
        }
        if !paths.insert(resolved.clone()) || declared.insert(id, resolved).is_some() {
            return Err("duplicate IMF asset id or path".into());
        }
    }
    if declared.len() != all_paths.len() || declared.get(&cpl_id) != Some(&cpl_path) {
        return Err("IMF ASSETMAP does not uniquely identify the chosen CPL".into());
    }
    let mut ids = Vec::new();
    cpl.collect("trackfileid", &mut ids);
    if ids.len() > MAX_RESOURCES {
        return Err("Too many IMF track resource references".into());
    }
    if ids.is_empty() {
        return Err("IMF CPL has no track files".into());
    }
    for id in ids {
        let file = declared
            .get(&uuid(id.leaf()?)?)
            .ok_or("IMF track ID missing from ASSETMAP")?;
        if !file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mxf"))
        {
            return Err("IMF track asset is not an MXF file".into());
        }
        let mut header = [0; 4];
        fs::File::open(file)
            .and_then(|mut f| f.read_exact(&mut header))
            .map_err(|e| e.to_string())?;
        if header != [0x06, 0x0e, 0x2b, 0x34] {
            return Err("IMF track asset has no MXF KLV header".into());
        }
    }
    let mut repeats = Vec::new();
    cpl.collect("repeatcount", &mut repeats);
    let mut total = 0u64;
    for n in repeats {
        let r = n
            .leaf()?
            .parse::<u64>()
            .map_err(|_| "invalid IMF repeat count")?;
        if !(1..=10_000).contains(&r) {
            return Err("IMF repeat count too large".into());
        }
        total = total.saturating_add(r);
    }
    if total > 100_000 {
        return Err("too many IMF repeated resources".into());
    }
    Ok(cpl_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root(suffix: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("picasso-imf-{}-{suffix}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    const CPL: &str = r#"<CompositionPlaylist xmlns="http://www.smpte-ra.org/schemas/2067-3/2016"><Id>urn:uuid:11111111-1111-1111-1111-111111111111</Id><ContentTitle>Test</ContentTitle><SegmentList><Segment><SequenceList><MainImageSequence><ResourceList><Resource><TrackFileId>urn:uuid:22222222-2222-2222-2222-222222222222</TrackFileId></Resource></ResourceList></MainImageSequence></SequenceList></Segment></SegmentList></CompositionPlaylist>"#;
    fn assetmap(asset: &str) -> String {
        format!(
            r#"<AssetMap xmlns="http://www.smpte-ra.org/schemas/429-9/2007/AM"><VolumeCount>1</VolumeCount><AssetList><Asset><Id>urn:uuid:11111111-1111-1111-1111-111111111111</Id><ChunkList><Chunk><Path>composition.xml</Path></Chunk></ChunkList></Asset><Asset><Id>urn:uuid:22222222-2222-2222-2222-222222222222</Id><ChunkList><Chunk><Path>{asset}</Path></Chunk></ChunkList></Asset></AssetList></AssetMap>"#
        )
    }
    #[test]
    fn imf_rejects_huge_durations_duplicate_fields_and_false_lengths() {
        let d = root("bounds");
        let cpl = d.join("composition.xml");
        fs::write(d.join("track.mxf"), [6, 14, 43, 52]).unwrap();
        fs::write(d.join("ASSETMAP.xml"), assetmap("track.mxf")).unwrap();
        for payload in [
            "<EditRate>999999999 0</EditRate>",
            "<IntrinsicDuration>18446744073709551615</IntrinsicDuration>",
            "<IntrinsicDuration>10</IntrinsicDuration><EntryPoint>8</EntryPoint><SourceDuration>4</SourceDuration>",
            "<IntrinsicDuration>1000000000</IntrinsicDuration><RepeatCount>10000</RepeatCount>",
            "<EntryPoint>1</EntryPoint><EntryPoint>2</EntryPoint>",
        ] {
            fs::write(
                &cpl,
                CPL.replace("<Resource>", &format!("<Resource>{payload}")),
            )
            .unwrap();
            assert!(validate_imf_cpl(&cpl).is_err(), "{payload}");
        }
        fs::write(&cpl, CPL).unwrap();
        fs::write(
            d.join("ASSETMAP.xml"),
            assetmap("track.mxf").replace(
                "<Path>track.mxf</Path>",
                "<Path>track.mxf</Path><Length>999</Length>",
            ),
        )
        .unwrap();
        assert!(validate_imf_cpl(&cpl).is_err());
        fs::write(
            d.join("ASSETMAP.xml"),
            assetmap("track.mxf").replace(
                "<Path>track.mxf</Path>",
                "<Path>track.mxf</Path><Length>4</Length>",
            ),
        )
        .unwrap();
        assert!(validate_imf_cpl(&cpl).is_ok());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn imf_rejects_external_encoded_traversal_and_entities_before_demuxer() {
        let d = root("unsafe");
        let cpl = d.join("composition.xml");
        fs::write(&cpl, CPL).unwrap();
        for path in [
            "../outside.mxf",
            "/tmp/outside.mxf",
            "https://example.invalid/evil.mxf",
            "file:/tmp/no.mxf",
            "C:/outside.mxf",
            "%2e%2e/outside.mxf",
            "..\\outside.mxf",
            "&#46;&#46;/outside.mxf",
        ] {
            fs::write(d.join("ASSETMAP.xml"), assetmap(path)).unwrap();
            assert!(validate_imf_cpl(&cpl).is_err(), "{path}");
            assert!(
                matches!(crate::probe(&cpl), Err(crate::DecodeError::Refused(_))),
                "{path}"
            );
        }
        fs::write(
            d.join("ASSETMAP.xml"),
            format!(
                "<!DOCTYPE AssetMap [<!ENTITY file SYSTEM 'file:///etc/passwd'>]>{}",
                assetmap("&file;")
            ),
        )
        .unwrap();
        assert!(validate_imf_cpl(&cpl).is_err());
        let renamed = d.join("video.mp4");
        fs::rename(&cpl, &renamed).unwrap();
        assert!(is_imf_cpl(&renamed));
        assert!(matches!(
            crate::probe(&renamed),
            Err(crate::DecodeError::Refused(_))
        ));
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn imf_checks_every_asset_including_unreferenced_symlinks_and_wrong_file_types() {
        let d = root("contained");
        let cpl = d.join("composition.xml");
        fs::write(&cpl, CPL).unwrap();
        let map = d.join("ASSETMAP.xml");
        fs::write(&map, assetmap("track.mxf")).unwrap();
        fs::write(d.join("track.mxf"), [0x06, 0x0e, 0x2b, 0x34]).unwrap();
        assert_eq!(
            validate_imf_cpl(&cpl).unwrap(),
            fs::canonicalize(&cpl).unwrap()
        );
        fs::write(d.join("track.mxf"), b"not MXF").unwrap();
        assert!(validate_imf_cpl(&cpl).is_err());
        #[cfg(unix)]
        {
            fs::remove_file(d.join("track.mxf")).unwrap();
            std::os::unix::fs::symlink(&cpl, d.join("track.mxf")).unwrap();
            assert!(validate_imf_cpl(&cpl).is_err());
        }
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    #[ignore = "requires official FFmpeg FATE countdown IMF package; set PICASSO_IMF_CPL to its CPL"]
    fn independently_authored_imf_decodes_actual_repeat_and_time_trim_frames() {
        use crate::{FrameProvider, VideoDecoder};
        let cpl = PathBuf::from(std::env::var_os("PICASSO_IMF_CPL").expect("PICASSO_IMF_CPL"));
        let info = crate::probe(&cpl).unwrap();
        assert_eq!((info.width, info.height, info.fps), (640, 360, (24, 1)));
        let mut decoder = VideoDecoder::open(&cpl).unwrap();
        let first = decoder.frame_at(0).unwrap();
        let repeated = decoder.frame_at(500_000).unwrap();
        let still = decoder.frame_at(900_000).unwrap();
        let last = decoder.frame_at(1_500_000).unwrap();
        assert_eq!((first.width, first.height), (640, 360));
        assert_eq!(repeated.rgba, still.rgba);
        assert_ne!(first.rgba, repeated.rgba);
        assert_ne!(last.rgba, repeated.rgba);
    }
    #[test]
    #[ignore = "requires official FFmpeg FATE countdown-audio IMF package; set PICASSO_IMF_AUDIO_CPL"]
    fn independently_authored_imf_pcm_resources_decode_at_exact_sample_boundaries() {
        use crate::audio::{AudioDecoder, probe_audio};
        let cpl = PathBuf::from(
            std::env::var_os("PICASSO_IMF_AUDIO_CPL").expect("PICASSO_IMF_AUDIO_CPL"),
        );
        let info = crate::probe(&cpl).unwrap();
        assert_eq!(info.audio_codec.as_deref(), Some("pcm_s24le"));
        assert_eq!(probe_audio(&cpl).unwrap(), Some(4_000_000));
        let original = cpl
            .parent()
            .unwrap()
            .join("WAV_46067ede-b80b-40fd-b19c-7ea157e5b1d6.mxf");
        let mut source = AudioDecoder::open(&original).unwrap().unwrap();
        let mut mix = AudioDecoder::open(&cpl).unwrap().unwrap();
        let direct = source.read_at(1000, 256).unwrap();
        assert!(direct.iter().any(|v| v.abs() > 0.0001));
        let first = mix.read_at(1000, 256).unwrap();
        let second = mix.read_at(25000, 256).unwrap();
        assert_eq!(first, direct);
        assert_eq!(second, direct);
    }
}
