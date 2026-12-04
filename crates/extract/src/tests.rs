use std::io::Write;
use std::path::Path;

use super::*;

/// A ZIP of `n` entries (named 0000, 0001…) whose directory records all point at one local
/// header and its data, `size` zeros: every entry reads the same bytes again, `n` times `size`
/// in all from a file of about `size / 1000` bytes.
pub(crate) fn overlapping_zip(path: &Path, n: u16, size: usize) {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("0000", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(&vec![0u8; size]).unwrap();
    let one = z.finish().unwrap().into_inner();
    let dir = zip::ZipArchive::new(std::io::Cursor::new(&one))
        .unwrap()
        .central_directory_start() as usize;
    // The one entry's directory record (its name at 46..50), and the end record (no comment).
    let (record, end) = one[dir..].split_at(one.len() - dir - 22);
    assert_eq!(&end[..4], b"PK\x05\x06");
    let mut out = one[..dir].to_vec();
    for i in 0..n {
        let mut r = record.to_vec();
        r[46..50].copy_from_slice(format!("{i:04}").as_bytes());
        out.extend_from_slice(&r);
    }
    let mut end = end.to_vec();
    end[8..10].copy_from_slice(&n.to_le_bytes());
    end[10..12].copy_from_slice(&n.to_le_bytes());
    let records = u32::try_from(record.len() * usize::from(n)).unwrap();
    end[12..16].copy_from_slice(&records.to_le_bytes());
    out.extend_from_slice(&end);
    std::fs::write(path, out).unwrap();
}

#[test]
fn volume_names() {
    let v = volume_key("Movie.2024.part02.rar").unwrap();
    assert_eq!(
        (v.base.as_str(), v.kind, v.index),
        ("Movie.2024", VolumeKind::RarPart, 2)
    );
    assert_eq!(volume_key("a.PART1.RAR").unwrap().index, 1);
    let old = volume_key("a.rar").unwrap();
    assert_eq!((old.kind, old.index), (VolumeKind::RarOld, 1));
    assert_eq!(volume_key("a.r00").unwrap().index, 2);
    assert_eq!(volume_key("a.r01").unwrap().index, 3);
    let s = volume_key("pics.7z.003").unwrap();
    assert_eq!(
        (s.base.as_str(), s.kind, s.index),
        ("pics", VolumeKind::Split, 3)
    );
    assert!(volume_key("a.zip").is_none());
    assert!(volume_key("report.pdf").is_none());
}

/// A name whose lowercase is longer in bytes than the name itself (`İ` to `i̇`): the base is
/// cut by the suffix's length, not at an offset measured in the lowercase.
#[test]
fn a_volume_name_whose_lowercase_is_longer() {
    let five = "İ".repeat(5);
    assert_eq!(
        volume_key(&format!("{five}.rar")).map(|v| v.base),
        Some(five.clone())
    );
    assert_eq!(
        volume_key(&format!("{five}.r00")).map(|v| v.base),
        Some(five.clone())
    );
    assert_eq!(
        volume_key(&format!("{five}.7z.001")).map(|v| v.base),
        Some(five.clone())
    );
    assert_eq!(
        volume_key(&format!("{five}.part2.rar")).map(|v| v.base),
        Some(five)
    );
    assert_eq!(volume_key("İ.rar").map(|v| v.base), Some("İ".to_owned()));
}
