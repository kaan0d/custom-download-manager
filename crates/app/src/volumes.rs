//! Archives in several files (#37): which file is which volume of what, so a rename on
//! completion keeps a set's volumes together.

/// `name` without the ASCII suffix that starts at `at` in `lower` (`name`'s lowercase): the
/// suffix ends `name` the same number of bytes from its end. Indexing `name` with an offset
/// measured in `lower` is wrong wherever lowercasing changes a character's byte length (`İ` is
/// 2 bytes, its lowercase `i̇` is 3): it slices into the wrong place or panics.
fn without_lower_suffix<'a>(name: &'a str, lower: &str, at: usize) -> &'a str {
    let suffix = lower.len() - at;
    name.get(..name.len() - suffix).unwrap_or(name)
}

/// How an archive is split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeKind {
    /// `x.part1.rar`, `x.part2.rar`… (RAR 3 and later).
    RarPart,
    /// `x.rar`, `x.r00`, `x.r01`… (older RAR): `x.rar` is volume 1.
    RarOld,
    /// `x.7z.001`, `x.zip.001`…: the archive cut in pieces, byte for byte.
    Split,
}

/// A file's place in a multi-volume archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// The name without its volume suffix and archive extension (`movie` for
    /// `movie.part2.rar`): volumes of one archive share it.
    pub base: String,
    pub kind: VolumeKind,
    /// 1-based.
    pub index: u32,
}

/// The volume `name` is, if it's one (case doesn't matter). A lone `x.rar` is volume 1 of an
/// old-style set, which may have no other volume.
pub fn volume_key(name: &str) -> Option<Volume> {
    let lower = name.to_lowercase();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // x.partN.rar
    if let Some(stem) = lower.strip_suffix(".rar")
        && let Some(i) = stem.rfind(".part")
        && digits(&stem[i + 5..])
    {
        return Some(Volume {
            base: without_lower_suffix(name, &lower, i).to_owned(),
            kind: VolumeKind::RarPart,
            index: stem[i + 5..].parse().ok()?,
        });
    }
    // x.rar, x.r00 → 1, 2
    if lower.ends_with(".rar") {
        return Some(Volume {
            base: without_lower_suffix(name, &lower, lower.len() - 4).to_owned(),
            kind: VolumeKind::RarOld,
            index: 1,
        });
    }
    if let Some(i) = lower.rfind(".r")
        && lower.len() - i == 4
        && digits(&lower[i + 2..])
    {
        return Some(Volume {
            base: without_lower_suffix(name, &lower, i).to_owned(),
            kind: VolumeKind::RarOld,
            index: lower[i + 2..].parse::<u32>().ok()? + 2,
        });
    }
    // x.7z.001, x.zip.001
    for ext in [".7z.", ".zip."] {
        if let Some(i) = lower.rfind(ext) {
            let num = &lower[i + ext.len()..];
            if num.len() == 3 && digits(num) {
                return Some(Volume {
                    base: without_lower_suffix(name, &lower, i).to_owned(),
                    kind: VolumeKind::Split,
                    index: num.parse().ok()?,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_are_named_by_their_set() {
        let v = volume_key("Movie.part2.rar").unwrap();
        assert_eq!(
            (v.base.as_str(), v.kind, v.index),
            ("Movie", VolumeKind::RarPart, 2)
        );
        let v = volume_key("x.r00").unwrap();
        assert_eq!((v.kind, v.index), (VolumeKind::RarOld, 2));
        assert_eq!(volume_key("x.rar").unwrap().index, 1);
        let v = volume_key("x.7z.003").unwrap();
        assert_eq!((v.kind, v.index), (VolumeKind::Split, 3));
        assert_eq!(volume_key("x.zip"), None);
        // A suffix whose lowercase is longer than itself keeps the name whole.
        assert_eq!(volume_key("İx.part1.rar").unwrap().base, "İx");
    }
}
