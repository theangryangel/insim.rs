//! Generate the Unicode-to-LFS code page lookup table.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::PathBuf,
};

use encoding_rs::Encoding;

const MAX_UNICODE: u32 = 0x10FFFF;
const BMP_SIZE: usize = 0x10000;
const PAGE_SIZE: usize = 64;
const BMP_PAGES: usize = BMP_SIZE / PAGE_SIZE;
// XXX: 8 is left off this by design to prevent double checking LATIN1
const CODEPAGES: [(char, &Encoding); 10] = [
    ('L', encoding_rs::WINDOWS_1252),
    ('G', encoding_rs::WINDOWS_1253),
    ('C', encoding_rs::WINDOWS_1251),
    ('E', encoding_rs::WINDOWS_1250),
    ('T', encoding_rs::WINDOWS_1254),
    ('B', encoding_rs::WINDOWS_1257),
    ('J', encoding_rs::SHIFT_JIS),
    ('H', encoding_rs::BIG5),
    ('S', encoding_rs::GBK),
    ('K', encoding_rs::EUC_KR),
];

/// Single-byte LFS code page overrides where LFS diverges from the WHATWG
/// `encoding_rs` mappings.
///
/// Borrowed from <https://github.com/simbroadcasts/parse-lfs-message/tree/master/src/decoders>:
/// - Japanese (`^J`, Shift-JIS): `0x5C` renders as `¥` (JIS X 0201 Roman) rather than `\`,
///   and `0x80` renders as `€` (LFS Euro addition).
/// - Traditional Chinese (`^H`, Big5): `0x80` renders as `€` (LFS Euro addition).
/// - Korean (`^K`, EUC-KR): `0x5C` renders as `₩` (KS X 1001 Won sign) rather than `\`,
///   and `0x80` renders as `€` (LFS Euro addition).
///
/// (`cp1252.ts` in `parse-lfs-message` is a Node >= 20 `TextDecoder` workaround and is not
/// needed here because `encoding_rs::WINDOWS_1252` already maps `0x80..=0x9F` accurately.)
const SINGLE_BYTE_OVERRIDES: &[(char, u8, char)] = &[
    ('J', 0x5c, '¥'),
    ('J', 0x80, '€'),
    ('H', 0x80, '€'),
    ('K', 0x5c, '₩'),
    ('K', 0x80, '€'),
];

#[derive(Debug, Clone)]
struct RangeMask {
    start: u32,
    end: u32,
    mask: u16,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let generated = emit_rust();
    let output_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .ok_or("could not resolve workspace root")?
        .join("insim_core/src/string/codepages_lut.rs");

    fs::write(&output_path, generated)?;

    Ok(())
}

fn encode_override(marker: char, ch: char) -> Option<u8> {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .find_map(|&(m, b, mapped)| (m == marker && mapped == ch).then_some(b))
}

fn is_encode_disallowed(marker: char, ch: char) -> bool {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .any(|&(m, b, mapped)| m == marker && b.is_ascii() && char::from(b) == ch && mapped != ch)
}

fn codepage_mask_for_char(ch: char) -> u16 {
    let mut buf = [0u8; 4];
    let s = ch.encode_utf8(&mut buf);

    CODEPAGES
        .iter()
        .enumerate()
        .fold(0, |mask, (i, &(marker, enc))| {
            if is_encode_disallowed(marker, ch) {
                return mask;
            }
            if encode_override(marker, ch).is_some() {
                return mask | (1 << i);
            }
            let (_, _, had_errors) = enc.encode(s);
            if !had_errors { mask | (1 << i) } else { mask }
        })
}

fn emit_rust() -> String {
    let mut unique_mask_set: BTreeSet<u16> = BTreeSet::new();
    let _ = unique_mask_set.insert(0);

    let mut bmp_masks = vec![0u16; BMP_SIZE];
    for (cp, slot) in bmp_masks.iter_mut().enumerate() {
        if let Some(ch) = char::from_u32(cp as u32) {
            let mask = codepage_mask_for_char(ch);
            *slot = mask;
            let _ = unique_mask_set.insert(mask);
        }
    }

    let mut astral_ranges: Vec<RangeMask> = Vec::new();
    for cp in (BMP_SIZE as u32)..=MAX_UNICODE {
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        let mask = codepage_mask_for_char(ch);
        if mask == 0 {
            continue;
        }
        let _ = unique_mask_set.insert(mask);
        if let Some(last) = astral_ranges.last_mut()
            && last.mask == mask
            && last.end + 1 == cp
        {
            last.end = cp;
            continue;
        }
        astral_ranges.push(RangeMask {
            start: cp,
            end: cp,
            mask,
        });
    }

    let unique_masks: Vec<u16> = unique_mask_set.into_iter().collect();
    assert!(
        unique_masks.len() <= u8::MAX as usize,
        "too many unique codepage masks for u8 index"
    );

    let mut stage1 = [0u16; BMP_PAGES];
    let mut stage2: Vec<[u8; PAGE_SIZE]> = Vec::new();
    let mut page_map: BTreeMap<[u8; PAGE_SIZE], u16> = BTreeMap::new();

    for (page_idx, chunk) in bmp_masks.as_chunks::<PAGE_SIZE>().0.iter().enumerate() {
        let mut page = [0u8; PAGE_SIZE];
        for (i, &mask) in chunk.iter().enumerate() {
            page[i] = unique_masks.binary_search(&mask).unwrap() as u8;
        }
        let id = if let Some(&existing) = page_map.get(&page) {
            existing
        } else {
            let next_id = u16::try_from(stage2.len()).expect("stage2 fits in u16");
            stage2.push(page);
            let _ = page_map.insert(page, next_id);
            next_id
        };
        stage1[page_idx] = id;
    }

    let mut out = String::new();
    writeln!(out, "// Generated by xtask codepage-lut").unwrap();
    writeln!(out, "static CODEPAGE_MARKER_SETS: &[&[char]] = &[").unwrap();

    for &mask in &unique_masks {
        let markers: Vec<_> = CODEPAGES
            .iter()
            .enumerate()
            .filter_map(|(i, (m, _))| {
                if mask & (1 << i) != 0 {
                    Some(format!("'{m}'"))
                } else {
                    None
                }
            })
            .collect();
        writeln!(out, "    &[{}],", markers.join(", ")).unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(out, "#[rustfmt::skip]").unwrap();
    writeln!(out, "static BMP_STAGE1: [u16; {BMP_PAGES}] = [").unwrap();
    for row in stage1.chunks(16) {
        let items: Vec<_> = row.iter().map(u16::to_string).collect();
        writeln!(out, "    {},", items.join(", ")).unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(out, "#[rustfmt::skip]").unwrap();
    writeln!(out, "static BMP_STAGE2: &[[u8; {PAGE_SIZE}]] = &[").unwrap();
    for page in &stage2 {
        writeln!(out, "    [").unwrap();
        for row in page.chunks(16) {
            let items: Vec<_> = row.iter().map(u8::to_string).collect();
            writeln!(out, "        {},", items.join(", ")).unwrap();
        }
        writeln!(out, "    ],").unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(out, "static ASTRAL_RANGES: &[(u32, u32, u8)] = &[").unwrap();
    for r in &astral_ranges {
        let idx = unique_masks.binary_search(&r.mask).unwrap();
        writeln!(out, "    ({}, {}, {}),", r.start, r.end, idx).unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(
        out,
        "/// Single-byte LFS code page overrides where LFS diverges from WHATWG `encoding_rs`."
    )
    .unwrap();
    writeln!(out, "///").unwrap();
    writeln!(
        out,
        "/// Borrowed from <https://github.com/simbroadcasts/parse-lfs-message/tree/master/src/decoders>:"
    )
    .unwrap();
    writeln!(
        out,
        "/// - Japanese (`^J`, Shift-JIS): `0x5C` -> `¥` (JIS X 0201 Roman), `0x80` -> `€` (LFS Euro)."
    )
    .unwrap();
    writeln!(
        out,
        "/// - Traditional Chinese (`^H`, Big5): `0x80` -> `€` (LFS Euro)."
    )
    .unwrap();
    writeln!(
        out,
        "/// - Korean (`^K`, EUC-KR): `0x5C` -> `₩` (KS X 1001 Won sign), `0x80` -> `€` (LFS Euro)."
    )
    .unwrap();
    writeln!(out, "const SINGLE_BYTE_OVERRIDES: &[(char, u8, char)] = &[").unwrap();
    for &(marker, byte, ch) in SINGLE_BYTE_OVERRIDES {
        writeln!(out, "    ('{marker}', 0x{byte:02x}, '{ch}'),").unwrap();
    }
    writeln!(out, "];").unwrap();

    out.push_str(
        "
#[inline]
pub(super) fn decode_override(marker: char, byte: u8) -> Option<char> {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .find_map(|&(m, b, ch)| (m == marker && b == byte).then_some(ch))
}

#[inline]
pub(super) fn has_decode_overrides(marker: char) -> bool {
    SINGLE_BYTE_OVERRIDES.iter().any(|&(m, _, _)| m == marker)
}

#[inline]
pub(super) fn encode_override(marker: char, ch: char) -> Option<u8> {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .find_map(|&(m, b, mapped)| (m == marker && mapped == ch).then_some(b))
}

#[inline]
pub(super) fn has_encode_overrides(marker: char) -> bool {
    SINGLE_BYTE_OVERRIDES.iter().any(|&(m, _, _)| m == marker)
}

#[inline]
pub(super) fn is_encode_disallowed(marker: char, ch: char) -> bool {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .any(|&(m, b, mapped)| m == marker && b.is_ascii() && char::from(b) == ch && mapped != ch)
}

#[inline]
pub(super) fn has_encode_disallowed(marker: char) -> bool {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .any(|&(m, b, mapped)| m == marker && b.is_ascii() && char::from(b) != mapped)
}

#[inline]
pub(super) fn is_any_encode_disallowed_byte(byte: u8) -> bool {
    SINGLE_BYTE_OVERRIDES
        .iter()
        .any(|&(_, b, mapped)| b == byte && b.is_ascii() && char::from(b) != mapped)
}

pub(super) fn lookup(ch: char) -> &'static [char] {
    let cp = ch as u32;
    let idx = if cp <= 0xffff {
        let page = BMP_STAGE1[(cp >> 6) as usize] as usize;
        BMP_STAGE2[page][(cp & 63) as usize] as usize
    } else {
        ASTRAL_RANGES
            .binary_search_by(|&(start, end, _)| {
                if cp < start {
                    std::cmp::Ordering::Greater
                } else if cp > end {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .map(|idx| ASTRAL_RANGES[idx].2 as usize)
            .unwrap_or(0)
    };
    CODEPAGE_MARKER_SETS[idx]
}
",
    );
    out
}
