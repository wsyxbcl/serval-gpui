//! Rebuild the selected Serval label hierarchies in a fresh standard XMP packet.
use std::io;
const HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const DK: &str = "http://www.digikam.org/ns/1.0/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const DC: &str = "http://purl.org/dc/elements/1.1/";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metadata {
    pub advanced: bool,
    pub remove_gps: bool,
    pub remove_comments: bool,
    pub remove_device: bool,
    pub time: bool,
    pub species: bool,
    pub individual: bool,
    pub rating: bool,
}
impl Default for Metadata {
    fn default() -> Self {
        Self {
            advanced: false,
            remove_gps: true,
            remove_comments: true,
            remove_device: true,
            time: true,
            species: true,
            individual: true,
            rating: true,
        }
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn array(name: &str, container: &str, values: &[String]) -> String {
    if values.is_empty() {
        return String::new();
    }
    let items = values
        .iter()
        .map(|v| format!("<rdf:li>{}</rdf:li>", escape(v)))
        .collect::<String>();
    format!("<{name}><rdf:{container}>{items}</rdf:{container}></{name}>")
}
impl Metadata {
    pub fn remove_name(&self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        (self.remove_gps
            && (n.contains("gps")
                || n.contains("location")
                || n.contains("latitude")
                || n.contains("longitude")
                || n.contains("altitude")
                || n.contains("iso6709")))
            || ((self.remove_comments || self.remove_gps)
                && matches!(
                    n.as_str(),
                    "comment" | "description" | "imagedescription" | "usercomment" | "xpcomment"
                ))
            || (self.remove_device
                && (n.contains("serial")
                    || matches!(
                        n.as_str(),
                        "cameraownername" | "cameraid" | "deviceid" | "imageuniqueid"
                    )))
    }
}

fn rebuild(xml: &[u8], keep: Metadata, picture_edit: bool) -> io::Result<Option<Vec<u8>>> {
    let xml = std::str::from_utf8(xml)
        .map_err(io::Error::other)?
        .trim_matches(|c: char| c == '\0' || c == '\u{feff}' || c.is_whitespace());
    // Some writers put an XML declaration inside the xpacket wrapper.
    let xml = if let Some(packet) = xml.strip_prefix("<?xpacket ") {
        packet
            .split_once("?>")
            .ok_or_else(|| io::Error::other("Incomplete XMP wrapper"))?
            .1
            .trim_start()
    } else {
        xml
    };
    let doc = roxmltree::Document::parse(xml).map_err(io::Error::other)?;
    if !doc.descendants().any(|n| n.has_tag_name((RDF, "RDF"))) {
        return Err(io::Error::other("Invalid embedded RDF"));
    }
    if keep.advanced {
        let mut remove: Vec<_> = doc
            .descendants()
            .filter(|n| n.is_comment() || n.is_pi())
            .map(|n| n.range())
            .collect();
        for node in doc.descendants().filter(|n| n.is_element()) {
            let name = node.tag_name().name();
            if picture_edit
                && matches!(
                    name,
                    "Regions" | "RegionInfo" | "RegionList" | "RegionInfoMP"
                )
            {
                return Err(io::Error::other(
                    "The picture has spatial annotations. Use Keep mode to omit regions before editing.",
                ));
            }
            let discard = |name: &str| {
                keep.remove_name(name)
                    || matches!(
                        name,
                        "Thumbnails"
                            | "Thumbnail"
                            | "PreviewImage"
                            | "JPEGInterchangeFormat"
                            | "JPEGInterchangeFormatLength"
                    )
                    || (picture_edit
                        && matches!(
                            name,
                            "Orientation"
                                | "ImageWidth"
                                | "ImageLength"
                                | "PixelXDimension"
                                | "PixelYDimension"
                                | "SubjectArea"
                                | "SubjectLocation"
                        ))
            };
            // rdf:Description is a structural element; dc:description is free text.
            if node.tag_name().namespace() != Some(RDF) && discard(name) {
                remove.push(node.range());
                continue;
            }
            for attr in node.attributes().filter(|a| discard(a.name())) {
                remove.push(attr.range());
            }
        }
        remove.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut cleaned = String::new();
        let mut pos = 0;
        for range in remove {
            if range.start >= pos {
                cleaned.push_str(&xml[pos..range.start]);
                pos = range.end;
            }
        }
        cleaned.push_str(&xml[pos..]);
        let checked = roxmltree::Document::parse(&cleaned).map_err(io::Error::other)?;
        if !checked.descendants().any(|n| n.has_tag_name((RDF, "RDF"))) {
            return Err(io::Error::other("Missing RDF after XMP filtering"));
        }
        return Ok(Some(cleaned.into_bytes()));
    }
    let mut tags = Vec::<Vec<&str>>::new();
    let mut rating = None;
    let mut dates = std::collections::BTreeMap::new();
    for desc in doc
        .descendants()
        .filter(|n| n.has_tag_name((RDF, "Description")))
    {
        if keep.time {
            for (ns, name, qname) in [
                (EXIF, "DateTimeOriginal", "exif:DateTimeOriginal"),
                (XMP, "CreateDate", "xmp:CreateDate"),
            ] {
                if let Some(value) = desc.attribute((ns, name)).or_else(|| {
                    desc.children()
                        .find(|n| n.has_tag_name((ns, name)))
                        .and_then(|n| n.text())
                }) {
                    let value = value.trim();
                    let valid = chrono::DateTime::parse_from_rfc3339(value).is_ok()
                        || chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
                            .is_ok()
                        || chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok();
                    if !valid {
                        return Err(io::Error::other("Unsupported embedded XMP capture time"));
                    }
                    dates.insert(qname, value);
                }
            }
        }
        if keep.rating
            && let Some(value) = desc.attribute((XMP, "Rating")).or_else(|| {
                desc.children()
                    .find(|n| n.has_tag_name((XMP, "Rating")))
                    .and_then(|n| n.text())
            })
        {
            let number = value.trim().parse::<f64>().map_err(io::Error::other)?;
            if number.fract() != 0. || !(-1.0..=5.0).contains(&number) {
                return Err(io::Error::other("Invalid embedded rating"));
            }
            rating = Some(number as i8);
        }
        for node in desc.children().filter(|n| {
            n.has_tag_name((LR, "hierarchicalSubject")) || n.has_tag_name((DK, "TagsList"))
        }) {
            let sep = if node.has_tag_name((LR, "hierarchicalSubject")) {
                '|'
            } else {
                '/'
            };
            for li in node
                .children()
                .filter(|n| n.has_tag_name((RDF, "Bag")) || n.has_tag_name((RDF, "Seq")))
                .flat_map(|n| n.children())
                .filter(|n| n.has_tag_name((RDF, "li")))
            {
                let Some(text) = li.text() else { continue };
                let path: Vec<_> = text.split(sep).collect();
                if path.len() >= 2
                    && ((path[0] == "Species" && keep.species)
                        || (path[0] == "Individual" && keep.individual))
                    && path.iter().all(|part| !part.is_empty())
                    && !tags.contains(&path)
                {
                    tags.push(path);
                }
            }
        }
    }
    if dates.is_empty() && rating.is_none() && tags.is_empty() {
        return Ok(None);
    }
    let mut xml = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="{RDF}" xmlns:lr="{LR}" xmlns:digiKam="{DK}" xmlns:xmp="{XMP}" xmlns:dc="{DC}" xmlns:exif="{EXIF}"><rdf:Description rdf:about="">"#
    );
    for (tag, date) in dates {
        xml.push_str(&format!("<{tag}>{date}</{tag}>"));
    }
    if let Some(rating) = rating {
        xml.push_str(&format!("<xmp:Rating>{rating}</xmp:Rating>"));
    }
    xml.push_str(&array(
        "lr:hierarchicalSubject",
        "Bag",
        &tags.iter().map(|path| path.join("|")).collect::<Vec<_>>(),
    ));
    xml.push_str(&array(
        "digiKam:TagsList",
        "Seq",
        &tags.iter().map(|path| path.join("/")).collect::<Vec<_>>(),
    ));
    xml.push_str(&array(
        "dc:subject",
        "Bag",
        &tags
            .iter()
            .map(|path| path.last().unwrap().to_string())
            .collect::<Vec<_>>(),
    ));
    xml.push_str("</rdf:Description></rdf:RDF></x:xmpmeta>");
    Ok(Some(xml.into_bytes()))
}

pub(super) fn restore(
    input: &[u8],
    out: &mut Vec<u8>,
    keep: Metadata,
    edited: bool,
) -> io::Result<()> {
    if !(keep.advanced || keep.time || keep.species || keep.individual || keep.rating) {
        return Ok(());
    }
    let mut pos = 2;
    let mut seen = false;
    while input.get(pos) == Some(&0xff) {
        while input.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let Some(&marker) = input.get(pos) else {
            break;
        };
        if matches!(marker, 0xda | 0xd9) {
            break;
        }
        let invalid = || io::Error::other("Invalid JPEG metadata segment");
        let len = input.get(pos + 1..pos + 3).ok_or_else(invalid)?;
        let end = pos + 1 + u16::from_be_bytes([len[0], len[1]]) as usize;
        let data = input.get(pos + 3..end).ok_or_else(invalid)?;
        if marker == 0xe1 {
            if data.starts_with(b"http://ns.adobe.com/xmp/extension/\0") {
                return Err(io::Error::other(
                    "Extended XMP needs a separate reader; file skipped",
                ));
            }
            if let Some(xml) = data.strip_prefix(HEADER) {
                if seen {
                    return Err(io::Error::other("Multiple embedded XMP packets"));
                }
                seen = true;
                if let Some(packet) = rebuild(xml, keep, edited)? {
                    let n =
                        u16::try_from(2 + HEADER.len() + packet.len()).map_err(io::Error::other)?;
                    let at = super::jpeg::metadata_offset(out)?;
                    out.splice(
                        at..at,
                        [0xff, 0xe1]
                            .into_iter()
                            .chain(n.to_be_bytes())
                            .chain(HEADER.iter().copied())
                            .chain(packet),
                    );
                }
            }
        }
        pos = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remove_keeps_labels_but_eliminates_nested_and_attribute_locations() {
        let source = format!(
            r#"<r:RDF xmlns:r="{RDF}" xmlns:e="{EXIF}" xmlns:l="{LR}"><r:Description e:SubjectArea="private" e:GPSLatitude="private"><!--private--><e:GPSLongitude>private</e:GPSLongitude><l:hierarchicalSubject><r:Bag><r:li>Species|Fox</r:li></r:Bag></l:hierarchicalSubject></r:Description></r:RDF>"#
        );
        let packet = rebuild(
            source.as_bytes(),
            Metadata {
                advanced: true,
                ..Default::default()
            },
            true,
        )
        .unwrap()
        .unwrap();
        let text = std::str::from_utf8(&packet).unwrap();
        assert!(!text.contains("private") && text.contains("Species|Fox"));
        assert!(roxmltree::Document::parse(text).is_ok());
    }
    #[test]
    fn sharing_packet_retains_selected_hierarchies_and_excludes_unrelated_values() {
        let source = format!(
            r#"<r:RDF xmlns:r="{RDF}" xmlns:l="{LR}" xmlns:x="{XMP}"><r:Description x:Rating="3.0"><l:hierarchicalSubject><r:Bag><r:li>Species|Mammal|A&amp;B</r:li><r:li>Individual|F01</r:li><r:li>Location|private</r:li></r:Bag></l:hierarchicalSubject></r:Description></r:RDF>"#
        );
        let packet = rebuild(
            source.as_bytes(),
            Metadata {
                individual: false,
                ..Default::default()
            },
            false,
        )
        .unwrap()
        .unwrap();
        let text = std::str::from_utf8(&packet).unwrap();
        assert!(
            text.contains("Species|Mammal|A&amp;B")
                && text.contains("Species/Mammal/A&amp;B")
                && text.contains(">A&amp;B<")
                && text.contains(">3<")
        );
        assert!(!text.contains("F01") && !text.contains("private"));
    }
}
