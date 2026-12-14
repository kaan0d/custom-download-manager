//! What a page holds, by `yt-dlp -J`: the title and the formats, turned into the few choices a
//! person picks from (one per resolution, plus audio only), as IDM's video panel offers them.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::proc::{self, ProcError};

#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub title: String,
    /// Seconds.
    pub duration: Option<f64>,
    pub formats: Vec<Format>,
    /// The uploader's subtitles, by name (#68).
    pub subtitles: Vec<Track>,
    /// The site's automatic captions (speech recognition, and their machine translations).
    pub automatic: Vec<Track>,
    /// The language the video is spoken in, when the site says (`en`, `pt-BR`).
    pub language: Option<String>,
    /// A plain file at this address, not a page or a stream (yt-dlp's `direct`). yt-dlp says
    /// nothing of its size then: the server is asked (`needs_size`, #320).
    pub direct: bool,
    /// yt-dlp said it had no JavaScript runtime for the site's qualities (#852,
    /// [`proc::missing_js_runtime`]): YouTube's list is short without one.
    pub needs_js_runtime: bool,
    /// yt-dlp had no reader for the site (its `extractor_key` is `Generic`, or `HTML5MediaEmbed`
    /// for a page's plain `<video>`), or the title is the one the page declares (#1076): it is
    /// the page's own, the frame's for a player embedded in another site's page (#1351), not one
    /// a site's reader knows the video by.
    pub page_titled: bool,
    /// The formats yt-dlp itself picks for the page by default (its `format_id` beside them:
    /// `401+251-7`), when it says: whose sound is the one a page that doesn't say which
    /// language is its original comes with (#1961).
    pub picked: Vec<String>,
}

impl Video {
    /// A plain file whose size nobody has said yet.
    pub fn needs_size(&self) -> bool {
        self.direct && self.formats.iter().all(|f| f.size.is_none())
    }

    /// The formats whose size nobody said, each a plain file at an address its server can be
    /// asked about (#2199): their index, address and headers.
    pub fn sizes_to_ask(&self) -> Vec<(usize, String, Headers)> {
        self.formats
            .iter()
            .enumerate()
            .filter(|(_, f)| f.size.is_none())
            .filter_map(|(i, f)| f.address.clone().map(|(a, h)| (i, a, h)))
            .collect()
    }

    /// The size the server of format `index` said: exact.
    pub fn set_format_size(&mut self, index: usize, size: u64) {
        if let Some(f) = self.formats.get_mut(index) {
            f.size = Some(size);
            f.approx = false;
        }
    }

    /// The size the file's server said.
    pub fn set_size(&mut self, size: u64) {
        for f in &mut self.formats {
            f.size = Some(size);
            f.approx = false;
        }
    }
}

/// One language of subtitles a page has (#68).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// yt-dlp's language code, what `--sub-langs` takes (`en`, `pt-BR`, `en-orig`).
    pub code: String,
    /// The site's name for it, else the code.
    pub name: String,
}

/// The HTTP headers yt-dlp sends for a format (name, value).
pub type Headers = Vec<(String, String)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Format {
    pub id: String,
    pub ext: String,
    pub height: Option<u32>,
    /// The picture's width, when the site says: with the height, whether the video stands
    /// upright (a phone's reel, whose 1080 is its width).
    pub width: Option<u32>,
    pub fps: Option<f64>,
    pub video: bool,
    pub audio: bool,
    /// Bytes, exact or estimated ([`Format::approx`]).
    pub size: Option<u64>,
    /// The size is an estimate: the site's own guess (`filesize_approx`), or the bitrate times
    /// the length; not the bytes that will come (#801).
    pub approx: bool,
    /// Kbit/s, when the site says (a stream's variants differ by it alone).
    pub tbr: Option<f64>,
    /// Comes as an HLS stream (yt-dlp's `protocol` `m3u8`, `m3u8_native`): its pieces make a
    /// proper file only once ffmpeg has put them into one (#569).
    pub hls: bool,
    /// yt-dlp's codecs (`av01.0.13M.08`, `opus`; `none` for the one that isn't there), when said.
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    /// yt-dlp's `dynamic_range` when not SDR: `HDR10`, `HDR10+`, `HDR12`, `HLG`, `DV` (#755).
    pub range: Option<String>,
    /// yt-dlp's `language_preference` (YouTube's original sound is above its dubs), `quality`
    /// and `audio_channels`: the first things its sorter weighs for the sound (`ba`).
    pub language_preference: Option<f64>,
    pub quality: Option<f64>,
    pub channels: Option<f64>,
    /// yt-dlp's `preference`: the site's own ranking, weighed before anything else.
    pub preference: Option<f64>,
    /// The language its sound is in, when the site says (`en`, `de`, `pt-BR`; #1961): YouTube's
    /// dubbed tracks are each their own format. None for one a selector can't name
    /// ([`language_code`]).
    pub language: Option<String>,
    /// Where a plain file of a format whose size yt-dlp didn't say is (#2199: Instagram's), and
    /// the headers yt-dlp would send for it: its server is asked the size
    /// ([`Video::sizes_to_ask`]). None for a stream (HLS, DASH) or one whose size is known or
    /// estimated.
    pub address: Option<(String, Headers)>,
}

/// One line of the choice list: what to show and what to ask yt-dlp for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// yt-dlp's `-f` selector: for a video or the sound as the site has it, the very formats the
    /// line was sized from (`401+251`), then, should the page no longer offer them, the nearest
    /// (#801).
    pub selector: String,
    /// The container of the result (for the file name).
    pub ext: String,
    /// The bytes of every stream it downloads (a video's picture and sound), or a conversion's
    /// estimate.
    pub size: Option<u64>,
    /// [`Choice::size`] is an estimate (shown as "~532 MB").
    pub approx: bool,
    /// The picture's height in pixels; none for the sound, or a file known only by its type.
    pub height: Option<u32>,
    /// Frames a second, rounded (`60`, `30`, `24`), when the site says.
    pub fps: Option<u32>,
    /// The picture's codec as people name it (`AV1`, `VP9`, `H.264`; [`codec_name`]).
    pub codec: Option<String>,
    /// `HDR` or `Dolby Vision`; `SDR` only beside an HDR line of the same height (#755).
    pub range: Option<String>,
    /// The sound's bitrate in kbit/s (the sound as the site has it, an MP3 at a constant one).
    pub kbps: Option<u32>,
    /// The language of the sound it downloads (#1961), when the page has several
    /// ([`sound_languages`]); none for a page with one.
    pub language: Option<String>,
}

#[derive(Deserialize)]
struct RawVideo {
    title: Option<String>,
    duration: Option<f64>,
    /// None when yt-dlp lists no formats: a video of one file, which the answer itself then
    /// describes (its `url`, `format_id`, `ext`: [`parse`]).
    #[serde(default)]
    formats: Option<Vec<RawFormat>>,
    /// The file's address, in an answer that is its one format.
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    subtitles: Option<std::collections::BTreeMap<String, Vec<RawSub>>>,
    #[serde(default)]
    automatic_captions: Option<std::collections::BTreeMap<String, Vec<RawSub>>>,
    language: Option<String>,
    /// The formats yt-dlp picked by default (`401+251-7`).
    #[serde(default)]
    format_id: Option<String>,
    /// `null` from some extractors (Wikimedia Commons'): not a plain file.
    #[serde(default)]
    direct: Option<bool>,
    extractor_key: Option<String>,
}

/// One file of a subtitle language (its formats: srt, vtt, json3…); only the name is read.
#[derive(Deserialize)]
struct RawSub {
    name: Option<String>,
}

/// Not subtitles, though yt-dlp lists them with them: a live stream's chat replay, comments
/// laid over the picture.
const NOT_SUBTITLES: [&str; 2] = ["live_chat", "danmaku"];

/// A page's subtitle languages, by name (the code when the site gives none).
fn tracks(raw: Option<std::collections::BTreeMap<String, Vec<RawSub>>>) -> Vec<Track> {
    let mut out: Vec<Track> = raw
        .unwrap_or_default()
        .into_iter()
        .filter(|(code, files)| !files.is_empty() && !NOT_SUBTITLES.contains(&code.as_str()))
        .map(|(code, files)| Track {
            name: files
                .iter()
                .find_map(|f| f.name.clone())
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| code.clone()),
            code,
        })
        .collect();
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// Subtitle languages that come without names, as yt-dlp lists an HLS stream's (`de`, `und`):
/// what [`tracks`] makes of them (`crate::manifest`).
pub(crate) fn unnamed_tracks(codes: impl IntoIterator<Item = String>) -> Vec<Track> {
    tracks(Some(
        codes
            .into_iter()
            .map(|code| (code, vec![RawSub { name: None }]))
            .collect(),
    ))
}

/// The size of `duration` seconds at `tbr` kbit/s (kbit/s × 125 = bytes/s), as yt-dlp's
/// `filesize_from_tbr` reckons it: the same operations in the same order, so a stream's variants
/// come out the same whether yt-dlp listed them or CDM read the stream itself
/// (`crate::manifest`).
pub(crate) fn estimate(duration: f64, tbr: f64) -> u64 {
    (duration * tbr * 125.0) as u64
}

#[derive(Deserialize)]
struct RawFormat {
    format_id: String,
    ext: Option<String>,
    height: Option<u32>,
    #[serde(default)]
    width: Option<u32>,
    fps: Option<f64>,
    vcodec: Option<String>,
    acodec: Option<String>,
    #[serde(default, deserialize_with = "size")]
    filesize: Option<u64>,
    #[serde(default, deserialize_with = "size")]
    filesize_approx: Option<u64>,
    tbr: Option<f64>,
    protocol: Option<String>,
    dynamic_range: Option<String>,
    language_preference: Option<f64>,
    quality: Option<f64>,
    audio_channels: Option<f64>,
    preference: Option<f64>,
    language: Option<String>,
    /// yt-dlp leaves out DRM formats when it chooses (unless asked to allow them).
    #[serde(default)]
    has_drm: Option<serde_json::Value>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    http_headers: Option<std::collections::BTreeMap<String, String>>,
}

/// A size as yt-dlp gives it: a count of bytes, or nothing known. Wikimedia Commons' transcodes
/// come with a negative estimate (`filesize_approx: -79319`, its bitrate unknown), which made
/// the whole page unreadable ("it gave no video information"): no size then, as for any other
/// that isn't a positive number.
fn size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_f64().filter(|f| *f > 0.0).map(|f| f as u64))
    })
    .filter(|n| *n > 0))
}

/// Whether `title` is only the last part of `page`'s address, which is what yt-dlp calls a video
/// on a site it has no page reader for (#345: on some servers that part is a long hash).
pub fn named_after_address(title: &str, page: &str) -> bool {
    let Some(last) = url::Url::parse(page).ok().and_then(|u| {
        u.path_segments()
            .and_then(|mut p| p.next_back().map(str::to_owned))
    }) else {
        return false;
    };
    let last = percent_encoding::percent_decode_str(&last).decode_utf8_lossy();
    let stem = last.rsplit_once('.').map_or(last.as_ref(), |(s, _)| s);
    !stem.is_empty() && title.trim() == stem
}

/// yt-dlp's `-J` answer with the real type of a file a server's program sends (#695): yt-dlp
/// takes a plain file's extension from its address (`stream.php?file=x.mp4` → `php`), lists it
/// so ("PHP") and then refuses to save it ("The extracted extension (php) is unusual and will
/// be skipped for safety reasons"). Such a format's extension is the one CDM names the file with
/// (`cdm_engine::naming`): its address's `file=` value's, else the server's type, which yt-dlp
/// gives a plain file as its format id (`video/mp4` → `mp4`). The answer is given as it came
/// when nothing in it is such a format, or it isn't JSON.
pub fn typed_scripts(json: Vec<u8>) -> Vec<u8> {
    let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&json) else {
        return json;
    };
    let mut changed = retype(&mut v);
    for list in ["formats", "requested_formats", "requested_downloads"] {
        if let Some(fs) = v.get_mut(list).and_then(serde_json::Value::as_array_mut) {
            for f in fs {
                changed |= retype(f);
            }
        }
    }
    match changed {
        true => serde_json::to_vec(&v).unwrap_or(json),
        false => json,
    }
}

/// [`typed_scripts`] for one format (or the chosen one's fields at the top): true when its
/// extension, a program's or a page's, became its file's type's.
fn retype(f: &mut serde_json::Value) -> bool {
    use cdm_engine::naming;
    let Some(ext) = f.get("ext").and_then(serde_json::Value::as_str) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if !naming::SCRIPT_EXTENSIONS.contains(&ext.as_str())
        && !naming::PAGE_EXTENSIONS.contains(&ext.as_str())
    {
        return false;
    }
    let text = |k: &str| f.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
    // The `file=` value's own extension, when the address has one.
    let from_address = url::Url::parse(text("url")).ok().and_then(|u| {
        let name = naming::address_name(&u);
        let (_, e) = name.rsplit_once('.')?;
        (!naming::is_script_name(&name) && naming::is_typed_extension(e))
            .then(|| e.to_ascii_lowercase())
    });
    // A plain file's format id is its type's subtype, as is or after an `f` (yt-dlp 2026.10:
    // `fmp4` for video/mp4; `webm`, `mpeg`): sound first when it has no picture.
    let id = text("format_id").to_ascii_lowercase();
    let vcodec = text("vcodec").to_ascii_lowercase();
    let acodec = text("acodec").to_ascii_lowercase();
    let families = match vcodec.as_str() {
        "none" => ["audio", "video"],
        _ => ["video", "audio"],
    };
    let from_type = || {
        [Some(id.as_str()), id.strip_prefix('f')]
            .into_iter()
            .flatten()
            .find_map(|subtype| {
                families
                    .iter()
                    .find_map(|k| naming::type_extension(&format!("{k}/{subtype}")))
            })
            .map(str::to_owned)
    };
    let from_declared_ext = || {
        let keys = match vcodec.as_str() {
            "none" => ["audio_ext", "video_ext"],
            _ => ["video_ext", "audio_ext"],
        };
        keys.iter().find_map(|k| {
            let e = text(k).trim();
            (!e.is_empty() && !e.eq_ignore_ascii_case("none") && naming::is_typed_extension(e))
                .then(|| e.to_ascii_lowercase())
        })
    };
    let from_protocol = || {
        text("protocol")
            .to_ascii_lowercase()
            .contains("m3u8")
            .then(|| "mp4".to_owned())
    };
    let from_codec = || codec_extension(&vcodec, &acodec).map(str::to_owned);
    let from_media_shape = || {
        let has_dim = |k: &str| {
            f.get(k)
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|n| n > 0)
        };
        (has_dim("height") || has_dim("width")).then(|| "mp4".to_owned())
    };
    match from_address
        .or_else(from_type)
        .or_else(from_declared_ext)
        .or_else(from_protocol)
        .or_else(from_codec)
        .or_else(from_media_shape)
    {
        Some(e) => {
            f["ext"] = serde_json::Value::String(e);
            true
        }
        None => false,
    }
}

/// Container extension inferred from yt-dlp's `vcodec`/`acodec` when `ext` was a script name.
fn codec_extension(vcodec: &str, acodec: &str) -> Option<&'static str> {
    let known = |c: &str| !c.is_empty() && c != "none" && c != "unknown";
    if known(vcodec) {
        if vcodec.starts_with("vp8") || vcodec.starts_with("vp9") || vcodec.starts_with("vp09") {
            return Some("webm");
        }
        if vcodec.starts_with("avc")
            || vcodec.starts_with("h264")
            || vcodec.starts_with("hev")
            || vcodec.starts_with("hvc")
            || vcodec.starts_with("hevc")
            || vcodec.starts_with("mp4v")
            || vcodec.starts_with("av01")
            || vcodec.starts_with("av1")
        {
            return Some("mp4");
        }
    } else if vcodec == "none" && known(acodec) {
        if acodec.starts_with("mp4a") || acodec.starts_with("aac") {
            return Some("m4a");
        }
        if acodec.starts_with("mp3") {
            return Some("mp3");
        }
        if acodec.starts_with("opus") || acodec.starts_with("vorbis") {
            return Some("ogg");
        }
        if acodec.starts_with("flac") {
            return Some("flac");
        }
    }
    None
}

/// yt-dlp's readers that know a video only from the page it is on, so its title is the page's
/// own: the generic one, and the one for a page's plain `<video>`/`<audio>` (`HTML5MediaEmbed`,
/// #1351: a player in a frame as often as not).
fn page_reader(extractor_key: &str) -> bool {
    ["Generic", "HTML5MediaEmbed"]
        .iter()
        .any(|k| extractor_key.eq_ignore_ascii_case(k))
}

/// Parse `yt-dlp -J` output.
pub fn parse(json: &[u8]) -> Option<Video> {
    let mut raw: RawVideo = serde_json::from_slice(json).ok()?;
    // A video of one file is its own format (#1458): yt-dlp lists no `formats` then and leaves
    // that one's `url`, `format_id` and `ext` in the answer itself, as for a plain file whose
    // server doesn't say it is a video (`application/octet-stream`). Read as an empty list, it
    // was "No video this can download on that page".
    let formats = match raw.formats.take() {
        Some(list) => list,
        None if raw.url.as_deref().is_some_and(|u| !u.is_empty()) => {
            serde_json::from_slice::<RawFormat>(json)
                .ok()
                .into_iter()
                .collect()
        }
        None => Vec::new(),
    };
    // yt-dlp: "none" means the stream isn't there; a missing codec is just unknown (plain
    // files on generic sites carry both).
    let has = |c: &Option<String>| c.as_deref() != Some("none");
    // An HLS stream's variants give their bitrate (BANDWIDTH) but no size, though yt-dlp knows
    // the duration: about bitrate × duration (kbit/s × 125 = bytes/s), as IDM shows it. A live
    // stream has no duration, and stays without one. Never for a plain file, whose server says
    // its exact size (`needs_size`, #320).
    let duration = raw
        .duration
        .filter(|d| d.is_finite() && *d > 0.0 && raw.direct != Some(true));
    let estimate = |tbr: Option<f64>| {
        let tbr = tbr.filter(|t| t.is_finite() && *t > 0.0)?;
        Some(estimate(duration?, tbr))
    };
    Some(Video {
        title: raw.title.unwrap_or_else(|| "video".into()),
        duration: raw.duration,
        formats: formats
            .into_iter()
            // yt-dlp never chooses a DRM format (`has_drm` true; "maybe" it still tries).
            .filter(|f| f.has_drm.as_ref().and_then(serde_json::Value::as_bool) != Some(true))
            .map(|f| {
                let size = f.filesize.or(f.filesize_approx).or_else(|| estimate(f.tbr));
                // A plain file yt-dlp gave no size for: its server can say (#2199).
                let plain = matches!(f.protocol.as_deref(), None | Some("http" | "https"));
                let address = f
                    .url
                    .filter(|u| {
                        size.is_none()
                            && plain
                            && url::Url::parse(u)
                                .is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
                    })
                    .map(|u| (u, f.http_headers.unwrap_or_default().into_iter().collect()));
                Format {
                    video: has(&f.vcodec),
                    audio: has(&f.acodec),
                    id: f.format_id,
                    ext: f.ext.unwrap_or_default(),
                    height: f.height,
                    width: f.width,
                    fps: f.fps.filter(|x| x.is_finite() && *x > 0.0),
                    approx: f.filesize.is_none(),
                    size,
                    address,
                    tbr: f.tbr,
                    hls: f.protocol.as_deref().is_some_and(|p| p.contains("m3u8")),
                    vcodec: f.vcodec,
                    acodec: f.acodec,
                    // SDR is none: what a stream's own playlist (`crate::manifest`) says too.
                    range: f.dynamic_range.filter(|r| !r.eq_ignore_ascii_case("SDR")),
                    language_preference: f.language_preference,
                    quality: f.quality,
                    channels: f.audio_channels,
                    preference: f.preference,
                    language: f.language.as_deref().and_then(language_code),
                }
            })
            .collect(),
        subtitles: tracks(raw.subtitles),
        automatic: tracks(raw.automatic_captions),
        language: raw.language,
        direct: raw.direct == Some(true),
        needs_js_runtime: false,
        page_titled: raw.extractor_key.as_deref().is_some_and(page_reader),
        picked: raw
            .format_id
            .as_deref()
            .map(|ids| ids.split('+').map(|i| i.trim().to_owned()).collect())
            .unwrap_or_default(),
    })
}

/// A subtitle language offered in the video window (#68).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubChoice {
    pub code: String,
    pub name: String,
    /// The site's automatic captions, not the uploader's.
    pub automatic: bool,
}

/// The subtitle languages to offer, the uploader's first (all of them), then the automatic
/// captions that are worth a place: the ones in the language spoken (YouTube marks them
/// `-orig`), and their translations into `wanted` (the interface language) and English. A
/// site's automatic list holds a translation into every language it knows, a hundred and more:
/// offered whole, the list would be useless.
pub fn sub_choices(v: &Video, wanted: &str) -> Vec<SubChoice> {
    let mut out: Vec<SubChoice> = v
        .subtitles
        .iter()
        .map(|t| SubChoice {
            code: t.code.clone(),
            name: t.name.clone(),
            automatic: false,
        })
        .collect();
    // `pt-BR` and `pt` are the same language here.
    let base = |c: &str| c.split(['-', '_']).next().unwrap_or(c).to_ascii_lowercase();
    let spoken = v.language.as_deref().map(base);
    let worth = |t: &Track| {
        t.code.ends_with("-orig")
            || spoken.as_deref() == Some(base(&t.code).as_str())
            || base(&t.code) == base(wanted)
            || base(&t.code) == "en"
    };
    for t in v.automatic.iter().filter(|t| worth(t)) {
        // The uploader's own in that language is the better one.
        if v.subtitles.iter().any(|u| u.code == t.code) {
            continue;
        }
        out.push(SubChoice {
            code: t.code.clone(),
            name: t.name.clone(),
            automatic: true,
        });
    }
    out
}

/// A page that lists videos (#69): a playlist, a channel, an album; what one look-up says of
/// it. Its videos are listed afterwards, streamed (`crate::playlist`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListPage {
    pub title: String,
    /// How many videos, when the site says (a playlist does, a channel doesn't).
    pub total: Option<u64>,
}

/// What a page is: one video, or a list of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Looked {
    Video(Video),
    List(ListPage),
}

#[derive(Deserialize)]
struct RawKind {
    #[serde(rename = "_type")]
    kind: Option<String>,
    title: Option<String>,
    playlist_count: Option<u64>,
}

/// Parse `yt-dlp -J` output: a video, or a list's first page (`_type: playlist`).
pub fn parse_looked(json: &[u8]) -> Option<Looked> {
    let kind: RawKind = serde_json::from_slice(json).ok()?;
    if kind.kind.as_deref() == Some("playlist") {
        return Some(Looked::List(ListPage {
            title: kind
                .title
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "playlist".into()),
            total: kind.playlist_count,
        }));
    }
    parse(json).map(Looked::Video)
}

/// How long one yt-dlp look-up may take. `proc::look_up` may run it twice (the second time
/// without the cookies, #352).
pub const LOOK_UP_TIMEOUT: Duration = Duration::from_secs(90);

/// Look `url` up with yt-dlp: one video (`--no-playlist`: a video in a playlist is that video),
/// or, for a page that is a list, only what it is and its first entry, flat (#69: never every
/// video of a 6,000-long playlist at once; `--flat-playlist -I 1:1` doesn't change a video's
/// look-up). yt-dlp's warnings stay on: the one saying it has no JavaScript runtime is how a
/// short YouTube list explains itself (#852, `Video::needs_js_runtime`).
pub fn look_up(exe: &Path, url: &str, browser: &proc::FromBrowser) -> Result<Looked, ProcError> {
    look_up_kept(exe, url, browser).map(|(looked, _)| looked)
}

/// [`look_up`], with yt-dlp's answer as it gave it: the browser's quality menu keeps it for the
/// download chosen there, which then doesn't read the page again (`video::Preloaded`).
pub fn look_up_kept(
    exe: &Path,
    url: &str,
    browser: &proc::FromBrowser,
) -> Result<(Looked, proc::LookedUp), ProcError> {
    let mut args: Vec<String> = [
        "-J",
        "--no-playlist",
        "--flat-playlist",
        "--playlist-items",
        "1:1",
    ]
    .map(String::from)
    .to_vec();
    // Kept until yt-dlp has answered.
    let (theirs, _cookies) = browser.args(url)?;
    args.extend(theirs);
    let out = match proc::look_up(exe, &args, url, LOOK_UP_TIMEOUT) {
        Ok(out) => out,
        Err(ProcError::Failed { message, .. })
            if is_forbidden_lookup(&message) && browser.referer.is_some() =>
        {
            let mut with_fetch = args;
            if let Some(extra) = sec_fetch_args(url, browser.referer.as_deref()) {
                with_fetch.extend(extra);
                proc::look_up(exe, &with_fetch, url, LOOK_UP_TIMEOUT)?
            } else {
                return Err(ProcError::Failed {
                    tool: "yt-dlp".into(),
                    message,
                });
            }
        }
        Err(e) => return Err(e),
    };
    let mut looked = parse_looked(&out.json).ok_or_else(|| ProcError::Failed {
        tool: "yt-dlp".into(),
        message: "it gave no video information".into(),
    })?;
    if let Looked::Video(v) = &mut looked {
        v.needs_js_runtime = proc::missing_js_runtime(&out.warnings, proc::js_runtime_here(exe));
    }
    Ok((looked, out))
}

/// yt-dlp's own words for a refusal ("HTTP Error 403: Forbidden"), not any "403" in a message
/// (a video's id or title can hold one).
fn is_forbidden_lookup(message: &str) -> bool {
    message.contains("HTTP Error 403")
}

fn sec_fetch_args(url: &str, referer: Option<&str>) -> Option<Vec<String>> {
    let target = url::Url::parse(url).ok()?;
    let ref_url = referer.and_then(|r| url::Url::parse(r).ok());
    let site = cdm_engine::download::sec_fetch_site(ref_url.as_ref(), &target);
    Some(vec![
        "--add-header".to_owned(),
        format!("Sec-Fetch-Site:{site}"),
        "--add-header".to_owned(),
        "Sec-Fetch-Mode:no-cors".to_owned(),
        "--add-header".to_owned(),
        "Sec-Fetch-Dest:video".to_owned(),
    ])
}

/// Look `url` up as one video (a list is an error here).
pub fn resolve(exe: &Path, url: &str, browser: &proc::FromBrowser) -> Result<Video, ProcError> {
    match look_up(exe, url, browser)? {
        Looked::Video(v) => Ok(v),
        Looked::List(l) => Err(ProcError::Failed {
            tool: "yt-dlp".into(),
            message: format!("the address is a list of videos ({})", l.title),
        }),
    }
}

/// The audio choice's label starts with this (the app shows it as is).
pub const AUDIO_ONLY: &str = "Audio only";
/// The selector of "Subtitles only": the chosen subtitles saved as files, no video or sound.
pub const SUBS_ONLY: &str = "subs:";
/// That choice's label.
pub const SUBS_ONLY_LABEL: &str = "Subtitles only";

/// "Subtitles only" after `choices`, when the page has subtitles or automatic captions (and
/// something to download at all). Not in the browser's quality menu, whose choice downloads at
/// once, with no subtitles chosen.
pub fn with_subtitles_only(mut choices: Vec<Choice>, v: &Video) -> Vec<Choice> {
    if !choices.is_empty() && (!v.subtitles.is_empty() || !v.automatic.is_empty()) {
        choices.push(Choice {
            label: SUBS_ONLY_LABEL.into(),
            selector: SUBS_ONLY.into(),
            ext: "srt".into(),
            ..Default::default()
        });
    }
    choices
}
/// The sound as the site has it, not converted (#70): its label starts with this.
pub const AUDIO_ORIGINAL: &str = "Audio only original";

/// Opus and FLAC choices' selectors (#70): the best sound converted by ffmpeg (Opus as is when
/// it already is Opus: yt-dlp then only moves it into an `.opus` file).
pub const OPUS: &str = "opus:";
pub const FLAC: &str = "flac:";

/// What an audio choice converts to: the file type, yt-dlp's `--audio-quality` if any, and the
/// sound it is made from (yt-dlp's `-f`: the best, or the best in a language, #1961).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioOut {
    pub format: &'static str,
    pub quality: Option<String>,
    /// `ba/b`, or `ba[language=de]/ba/b`: that language's best sound, else the best (the
    /// original's).
    pub sound: String,
}

/// The conversion an audio choice's selector asks for (MP3 #32, Opus and FLAC #70), its sound's
/// language after it when the page has several (`mp3:320[language=de]`, #1961); none for a video
/// or the original sound.
pub fn audio_conversion(selector: &str) -> Option<AudioOut> {
    let (base, language) = conversion_parts(selector)?;
    let sound = match language {
        Some(filter) => format!("ba{filter}/ba/b"),
        None => "ba/b".to_owned(),
    };
    if let Some(q) = mp3_quality(base) {
        return Some(AudioOut {
            format: "mp3",
            quality: Some(q),
            sound,
        });
    }
    let format = match base {
        OPUS => "opus",
        FLAC => "flac",
        _ => return None,
    };
    Some(AudioOut {
        format,
        quality: None,
        sound,
    })
}

/// A conversion's selector cut into its own (`mp3:320`, `opus:`) and its language's filter
/// (`[language=de]`, `[language^=de]`), when that is the only thing after it. None for a selector
/// that is neither.
fn conversion_parts(selector: &str) -> Option<(&str, Option<&str>)> {
    let (base, filter) = match selector.find('[') {
        Some(i) => (&selector[..i], Some(&selector[i..])),
        None => (selector, None),
    };
    if !(base.starts_with(MP3) || base == OPUS || base == FLAC) {
        return None;
    }
    match filter {
        None => Some((base, None)),
        Some(f) if filter_language(f).is_some() => Some((base, Some(f))),
        Some(_) => None,
    }
}

/// The language a filter names: `[language=de]` (that very track) or `[language^=de]` (any of
/// that language, `de-DE` too); none for anything else.
fn filter_language(filter: &str) -> Option<&str> {
    let code = filter
        .strip_prefix("[language^=")
        .or_else(|| filter.strip_prefix("[language="))?
        .strip_suffix(']')?;
    language_code(code).map(|_| code)
}

/// A sound's language as a format selector can name it (#1961): letters, digits and `-`, as
/// yt-dlp's codes are (`en`, `pt-BR`, `en-desc`); none for anything else (`und`, an empty one,
/// one with selector syntax in it).
pub fn language_code(code: &str) -> Option<String> {
    let code = code.trim();
    (!code.is_empty()
        && code.len() <= 24
        && !code.eq_ignore_ascii_case("und")
        && !code.eq_ignore_ascii_case("none")
        && code.starts_with(|c: char| c.is_ascii_alphabetic())
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| code.to_owned())
}

/// The filter that picks a sound in `code` (#1961): that very track (`[language=pt-BR]`), or,
/// `loose`, any of its language (`[language^=pt]`: a preference in Options, `pt-BR` and `pt-PT`
/// alike). None when `code` is no language ([`language_code`]).
pub fn language_filter(code: &str, loose: bool) -> Option<String> {
    let code = language_code(code)?;
    Some(match loose {
        true => format!("[language^={}]", base_language(&code)),
        false => format!("[language={code}]"),
    })
}

/// A language's code without its region or script (`pt` of `pt-BR`), lower case.
pub fn base_language(code: &str) -> String {
    code.split(['-', '_'])
        .next()
        .unwrap_or(code)
        .to_ascii_lowercase()
}

/// `selector` taking its sound in the language `filter` names first (#1961), as it was
/// otherwise: each alternative that takes the best sound (`bv*+ba`, `ba`) is tried with the
/// filter first (`bv*+ba[language=de]/bv*+ba`), and a conversion gets it after it
/// (`mp3:320[language=de]`). A page without that language comes with the sound it had before,
/// the original's. Formats named by their ID, and the best files of both, are left as they are.
pub fn with_language(selector: &str, filter: &str) -> String {
    if filter_language(filter).is_none() {
        return selector.to_owned();
    }
    if let Some((base, _)) = conversion_parts(selector) {
        return format!("{base}{filter}");
    }
    let mut out: Vec<String> = Vec::new();
    for alt in selector.split('/') {
        let filtered = alt
            .split('+')
            .map(|part| {
                let (base, rest) = part.find('[').map_or((part, ""), |i| part.split_at(i));
                let best_sound = matches!(base.trim(), "ba" | "ba*" | "bestaudio" | "bestaudio*");
                if best_sound && !rest.contains("[language") {
                    format!("{base}{filter}{rest}")
                } else {
                    part.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("+");
        for a in [filtered, alt.to_owned()] {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out.join("/")
}

/// An MP3 choice's selector: `mp3:<kbps>`, the best sound converted to MP3 by ffmpeg at that
/// constant bitrate, or `mp3:0` at its best variable one (`VideoJob::start`; #32).
pub const MP3: &str = "mp3:";

/// The MP3 bitrates offered, best first.
pub const MP3_RATES: [u32; 4] = [320, 256, 192, 128];

/// yt-dlp's `--audio-quality` for an MP3 choice's `<kbps>` (`MP3`): `0` (the best variable
/// bitrate) or a bitrate CDM offers, written exactly (`192`, not `+192` or `0192`); none for
/// anything else.
pub fn mp3_quality(selector: &str) -> Option<String> {
    let kbps = selector.strip_prefix(MP3)?;
    if kbps == "0" {
        return Some("0".into());
    }
    MP3_RATES
        .iter()
        .find(|k| k.to_string() == kbps)
        .map(|k| format!("{k}K"))
}

/// Containers that only ever hold sound.
fn audio_container(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "m4a" | "mp3" | "opus" | "aac" | "flac" | "wav" | "weba" | "oga" | "mka"
    )
}

/// The sound as the site has it: `ba`, or a choice's very format before it (`251/ba`, #801).
pub fn original_sound(selector: &str) -> bool {
    selector == "ba" || selector.ends_with("/ba")
}

/// A choice that saves only the sound (no picture to show subtitles on, #68).
pub fn is_audio(c: &Choice) -> bool {
    sound_only(&c.selector, &c.ext)
}

/// A selector and file type that save only the sound: a choice ([`is_audio`]) or a playlist's
/// quality (saved in the Music category's folder, #611).
pub fn sound_only(selector: &str, ext: &str) -> bool {
    original_sound(selector) || audio_conversion(selector).is_some() || audio_container(ext)
}

/// A choice whose file can hold subtitles put into it (yt-dlp's `--embed-subs` with SRT).
pub fn holds_subtitles(c: &Choice) -> bool {
    matches!(
        c.ext.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "mov" | "m4v"
    )
}

/// Would merging (ffmpeg) bring a better video than the ones already carrying their sound (#351)?
/// YouTube's only such format is 360p, and without a JavaScript runtime yt-dlp often has none:
/// the list then holds the sound alone, so the window must say why.
pub fn needs_merging(v: &Video) -> bool {
    let best = |merging: bool| {
        v.formats
            .iter()
            .filter(|f| f.video && (merging || f.audio))
            .filter_map(|f| f.height)
            .max()
    };
    best(true) > best(false)
}

/// A format selector for yt-dlp without ffmpeg (#569): each of its "best" picks (`ba`,
/// `b[height=720]`) tried first among the formats that come as a file, then as it was. An HLS
/// stream's pieces are joined as they come: without ffmpeg to put them into the container they
/// were named for, YouTube's HLS sound is raw AAC under an `.mp4` name, which no player opens
/// as one. A merge (`bv*+ba`, which needs ffmpeg anyway) and a format named by its ID (the one
/// asked for) are left as they are.
pub fn without_remuxing(selector: &str) -> String {
    const BEST: [&str; 10] = [
        "b",
        "ba",
        "bv",
        "b*",
        "ba*",
        "bv*",
        "best",
        "bestaudio",
        "bestvideo",
        "best*",
    ];
    selector
        .split('/')
        .map(|alt| {
            let base = alt.split('[').next().unwrap_or(alt).trim();
            if BEST.contains(&base) && !alt.contains('+') && !alt.contains("protocol") {
                format!("{alt}[protocol!*=m3u8]/{alt}")
            } else {
                alt.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// yt-dlp's preference among picture codecs (its format sorter's `vcodec`, best highest): AV1,
/// VP9 profile 2, VP9, H.265, H.264, VP8, MPEG-4 and H.263, Theora; 1 for one it doesn't know,
/// 0 for none.
pub(crate) fn picture_rank(c: Option<&str>) -> u8 {
    let Some(c) = c else { return 1 };
    let c = c.to_ascii_lowercase();
    let any = |p: &[&str]| p.iter().any(|x| c.starts_with(x));
    match c.as_str() {
        "none" => 0,
        _ if any(&["av01", "av1"]) => 10,
        _ if any(&["vp9.2", "vp09.02", "vp9.02", "vp09.2"]) => 9,
        _ if any(&["vp9", "vp09"]) => 8,
        _ if any(&["h265", "x265", "hv", "hev"]) => 7,
        _ if any(&["h264", "x264", "avc"]) => 6,
        _ if any(&["vp8", "vp08"]) => 5,
        _ if any(&["mp4v", "h263"]) => 4,
        _ if any(&["theora"]) => 3,
        _ => 2,
    }
}

/// yt-dlp's preference among sound codecs (its sorter's `acodec`, best highest).
pub(crate) fn sound_rank(c: Option<&str>) -> u8 {
    let Some(c) = c else { return 1 };
    let c = c.to_ascii_lowercase();
    let any = |p: &[&str]| p.iter().any(|x| c.starts_with(x));
    match c.as_str() {
        "none" => 0,
        _ if any(&["flac", "alac"]) => 13,
        _ if any(&["wav", "aiff"]) => 12,
        _ if any(&["opus"]) => 11,
        _ if any(&["vorbis", "ogg"]) => 10,
        _ if any(&["aac"]) => 9,
        _ if any(&["m4", "mp4"]) => 8,
        _ if any(&["mp3"]) => 7,
        _ if any(&["ac4", "ac-4"]) => 6,
        _ if any(&["ec3", "eac3", "ec-3", "eac-3", "e-ac-3", "e-ac3"]) => 5,
        _ if any(&["ac3", "ac-3"]) => 4,
        _ if any(&["dts"]) => 3,
        _ => 2,
    }
}

/// A picture codec as people name it (#755): `AV1`, `VP9`, `H.265` (Dolby Vision's too),
/// `H.264`, `VP8`, `MPEG-4`, `H.263`, `Theora`; none when yt-dlp doesn't say, or names one
/// of its own.
pub fn codec_name(vcodec: Option<&str>) -> Option<&'static str> {
    let c = vcodec?.trim().to_ascii_lowercase();
    // Dolby Vision's names say the codec under it.
    if c.starts_with("dvh") {
        return Some("H.265");
    }
    if c.starts_with("dav1") {
        return Some("AV1");
    }
    if c.starts_with("dva") {
        return Some("H.264");
    }
    match picture_rank(Some(&c)) {
        10 => Some("AV1"),
        8 | 9 => Some("VP9"),
        7 => Some("H.265"),
        6 => Some("H.264"),
        5 => Some("VP8"),
        4 if c.starts_with("mp4v") => Some("MPEG-4"),
        4 => Some("H.263"),
        3 => Some("Theora"),
        _ => None,
    }
}

/// What a `[vcodec^=…]` filter takes for a picture codec as yt-dlp spells it (#1465): the codec's
/// own name before its profile (`av01` of `av01.0.13M.08`, `vp09` of `vp09.02.51.10`, `vp9`,
/// `avc1`, `hev1`), the way that site spells it again in a new look-up. None for none, or a name
/// a filter can't take unquoted.
fn vcodec_family(vcodec: Option<&str>) -> Option<&str> {
    let c = vcodec?.trim();
    let family = c.split('.').next().unwrap_or(c);
    (!family.is_empty()
        && !family.eq_ignore_ascii_case("none")
        && family
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
    .then_some(family)
}

/// yt-dlp's preference among dynamic ranges (its sorter's `hdr:12`, best highest).
fn range_rank(r: Option<&str>) -> u8 {
    match r.map(str::to_ascii_uppercase).as_deref() {
        Some("HDR12") => 6,
        Some("HDR10+") => 5,
        Some("HDR10") => 4,
        Some("HLG") => 3,
        Some("DV") => 2,
        _ => 1,
    }
}

/// A dynamic range as a line says it (#755): `HDR`, `Dolby Vision`; none for SDR (or unknown).
fn range_name(r: Option<&str>) -> Option<&'static str> {
    match r.map(str::to_ascii_uppercase).as_deref() {
        None | Some("SDR" | "") => None,
        Some("DV") => Some("Dolby Vision"),
        Some(_) => Some("HDR"),
    }
}

/// Whether yt-dlp's `-f` takes `id` as that format's ID: plain characters only (no selector
/// syntax), and none of the words it reads otherwise (`best`, `mp4`: the best of that type).
fn plain_id(id: &str) -> bool {
    const WORDS: [&str; 30] = [
        "b",
        "w",
        "best",
        "worst",
        "b*",
        "w*",
        "bv",
        "ba",
        "wv",
        "wa",
        "bestvideo",
        "bestaudio",
        "worstvideo",
        "worstaudio",
        "all",
        "mergeall",
        "3gp",
        "aac",
        "flv",
        "m4a",
        "mp3",
        "mp4",
        "ogg",
        "wav",
        "webm",
        "mov",
        "mkv",
        "opus",
        "flac",
        "m4v",
    ];
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !WORDS.contains(&id.to_ascii_lowercase().as_str())
}

/// `a` against `b` where a bigger value is better and the unknown is `default`.
fn more(a: Option<f64>, b: Option<f64>, default: f64) -> std::cmp::Ordering {
    a.unwrap_or(default).total_cmp(&b.unwrap_or(default))
}

/// The page's sounds alone, best first, as yt-dlp's `ba` takes them: the spoken language's
/// (YouTube's original before its dubs), the site's quality, channels, codec (Opus before AAC),
/// size, bitrate. Without ffmpeg one that comes as a file goes first (#569: an HLS one stays its
/// raw pieces).
fn sounds(v: &Video, can_merge: bool) -> Vec<&Format> {
    let mut out: Vec<&Format> = v.formats.iter().filter(|f| f.audio && !f.video).collect();
    out.sort_by(|a, b| {
        (can_merge || !b.hls)
            .cmp(&(can_merge || !a.hls))
            .then(more(b.preference, a.preference, 0.0))
            .then(more(b.language_preference, a.language_preference, -1.0))
            .then(more(b.quality, a.quality, -1.0))
            .then(more(b.channels, a.channels, 0.0))
            .then(sound_rank(b.acodec.as_deref()).cmp(&sound_rank(a.acodec.as_deref())))
            .then(b.size.unwrap_or(0).cmp(&a.size.unwrap_or(0)))
            .then(more(b.tbr, a.tbr, 0.0))
            .then(a.hls.cmp(&b.hls))
            .then(b.id.cmp(&a.id))
    });
    out
}

/// One video line before it is labelled: the format it downloads and what it shows.
struct Line<'a> {
    format: &'a Format,
    height: u32,
    fps: Option<u32>,
    codec: Option<&'static str>,
    range: Option<&'static str>,
}

/// A video line's words (#755, #1465): its height and the file it makes, then the picture's
/// codec, the frame rate and the range: `2160p MP4 · VP9 · 60 fps · HDR`. The file type alone
/// doesn't say the codec (every merged video is an MP4, whatever its picture), so both are said;
/// the codec only when yt-dlp names one CDM knows ([`codec_name`]).
fn video_label(
    height: u32,
    ext: &str,
    codec: Option<&str>,
    fps: Option<u32>,
    range: Option<&str>,
) -> String {
    let mut parts = vec![match ext.trim() {
        "" => format!("{height}p"),
        ext => format!("{height}p {}", ext.to_uppercase()),
    }];
    parts.extend(codec.map(str::to_owned));
    parts.extend(fps.map(|f| format!("{f} fps")));
    parts.extend(range.map(str::to_owned));
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

/// The video lines, best first: one for each height, frame rate, codec and range the page
/// offers (#755: AV1 and VP9 of one height, its HDR and SDR, are each their own), each the very
/// format it was sized from, merged with the best sound (`audio`) when ffmpeg is there (#801:
/// the size shown is the size that comes). Without ffmpeg only formats that carry both.
fn videos(v: &Video, can_merge: bool, audio: Option<&Format>) -> Vec<Choice> {
    lines_of(v, can_merge, audio, false)
}

/// The picture without its sound (the browser's "Video only, no sound"): one line for each
/// height, frame rate, codec and range the page offers as a picture alone, best first, each that
/// very format and nothing merged with it, in its own file. Without ffmpeg (`can_merge` false)
/// only those that come as a file: an HLS one's pieces need it. None for a page whose pictures
/// all carry their sound.
pub fn silent_choices(v: &Video, can_merge: bool) -> Vec<Choice> {
    lines_of(v, can_merge, None, true)
}

/// [`videos`], or with `silent` [`silent_choices`]: the pictures alone, each its own format.
fn lines_of(v: &Video, can_merge: bool, audio: Option<&Format>, silent: bool) -> Vec<Choice> {
    let candidates = v.formats.iter().filter(|f| {
        f.video
            && f.height.is_some()
            && if silent {
                !f.audio && (can_merge || !f.hls)
            } else {
                can_merge || f.audio
            }
    });
    // The format that stands for a line: one that comes as a file (an HLS variant's size is
    // its peak bitrate's guess), with an exact size, the bigger; with ffmpeg, a picture alone
    // (merged with the best sound, not with its own).
    let better = |a: &Format, b: &Format| {
        (can_merge && !a.audio)
            .cmp(&(can_merge && !b.audio))
            .then(more(a.preference, b.preference, 0.0))
            .then((!a.hls).cmp(&!b.hls))
            .then((a.size.is_some() && !a.approx).cmp(&(b.size.is_some() && !b.approx)))
            .then(range_rank(a.range.as_deref()).cmp(&range_rank(b.range.as_deref())))
            .then(picture_rank(a.vcodec.as_deref()).cmp(&picture_rank(b.vcodec.as_deref())))
            .then(a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)))
            .then(more(a.tbr, b.tbr, 0.0))
            .then(a.id.cmp(&b.id))
    };
    let mut lines: Vec<Line> = Vec::new();
    for f in candidates {
        let line = Line {
            format: f,
            height: f.height.unwrap_or(0),
            fps: f.fps.map(|x| x.round() as u32).filter(|x| *x > 0),
            codec: codec_name(f.vcodec.as_deref()),
            range: range_name(f.range.as_deref()),
        };
        let same = |l: &Line| {
            l.height == line.height
                && l.fps == line.fps
                && l.codec == line.codec
                && l.range == line.range
                && ((can_merge && !silent) || l.format.ext == line.format.ext)
        };
        match lines.iter_mut().find(|l| same(l)) {
            Some(l) if better(f, l.format).is_gt() => *l = line,
            Some(_) => {}
            None => lines.push(line),
        }
    }
    // Best first, as yt-dlp sorts them: height, frame rate, HDR, codec, size.
    lines.sort_by(|a, b| {
        b.height
            .cmp(&a.height)
            .then(b.fps.cmp(&a.fps))
            .then(range_rank(b.format.range.as_deref()).cmp(&range_rank(a.format.range.as_deref())))
            .then(
                picture_rank(b.format.vcodec.as_deref())
                    .cmp(&picture_rank(a.format.vcodec.as_deref())),
            )
            .then(b.format.size.unwrap_or(0).cmp(&a.format.size.unwrap_or(0)))
            .then(a.format.id.cmp(&b.format.id))
    });
    // SDR said only where the same height has HDR too.
    let hdr: std::collections::HashSet<u32> = lines
        .iter()
        .filter(|l| l.range.is_some())
        .map(|l| l.height)
        .collect();
    lines
        .iter()
        .map(|l| {
            let f = l.format;
            let h = l.height;
            let range = l.range.or_else(|| hdr.contains(&h).then_some("SDR"));
            // With its sound: merged with the best one, unless it carries its own.
            let sound = audio.filter(|_| can_merge && !f.audio && !silent);
            let exact = match sound {
                Some(a) => {
                    (plain_id(&f.id) && plain_id(&a.id)).then(|| format!("{}+{}", f.id, a.id))
                }
                None => plain_id(&f.id).then(|| f.id.clone()),
            };
            // Should the page no longer offer that very format (servers left out, #94; a new
            // look-up's other IDs), the nearest of that height in the codec the line names
            // (#1465: yt-dlp's best of a height is often another codec), then of any codec
            // rather than none.
            let same = l.codec.and(vcodec_family(f.vcodec.as_deref()));
            let near = match (can_merge, same) {
                // The picture alone: the nearest picture alone, never one with sound.
                _ if silent => match same {
                    Some(v) => format!("bv[height={h}][vcodec^={v}]/bv[height={h}]"),
                    None => format!("bv[height={h}]"),
                },
                (true, Some(v)) => {
                    format!("bv*[height={h}][vcodec^={v}]+ba/bv*[height={h}]+ba/b[height={h}]")
                }
                (true, None) => format!("bv*[height={h}]+ba/b[height={h}]"),
                (false, Some(v)) => format!("b[height={h}][vcodec^={v}]/b[height={h}]"),
                (false, None) => format!("b[height={h}]"),
            };
            let ext = if can_merge && !silent {
                "mp4".to_owned()
            } else {
                f.ext.clone()
            };
            // A site's sizes are its own to say: the most a u64 holds, never past it.
            let size = f
                .size
                .map(|s| s.saturating_add(sound.and_then(|a| a.size).unwrap_or(0)));
            let approx =
                f.approx || exact.is_none() || sound.is_some_and(|a| a.approx || a.size.is_none());
            Choice {
                label: video_label(h, &ext, l.codec, l.fps, range),
                selector: exact.map_or_else(|| near.clone(), |e| format!("{e}/{near}")),
                ext,
                size,
                approx,
                height: Some(h),
                fps: l.fps,
                codec: l.codec.map(str::to_owned),
                range: range.map(str::to_owned),
                kbps: None,
                language: None,
            }
        })
        .collect()
}

/// The most compatible choice's label starts with this (#1439).
pub const COMPATIBLE: &str = "Most compatible (H.264 + AAC)";

/// The most compatible choice (#1439): an H.264 picture with AAC sound, in an MP4.
pub fn is_compatible(c: &Choice) -> bool {
    c.label.starts_with(COMPATIBLE)
}

/// An H.264 picture (`avc1.64002A`, `avc3`, `h264`), not Dolby Vision's (`dva1`).
fn h264(vcodec: Option<&str>) -> bool {
    picture_rank(vcodec) == 6
}

/// AAC sound (`mp4a.40.2`, `aac`).
fn aac(acodec: Option<&str>) -> bool {
    acodec.is_some_and(|c| {
        let c = c.trim().to_ascii_lowercase();
        c.starts_with("mp4a") || c.starts_with("aac")
    })
}

/// yt-dlp's `-f` for the most compatible quality (#1439): the best H.264 picture joined to the
/// best AAC sound when ffmpeg is there (`can_merge`), else the best file carrying both; at most
/// `height` when given. A playlist's quality for every video, and a video's choice should the
/// page no longer offer the very formats it was sized from. Never a conversion: a page without
/// them has no such quality.
pub fn compatible_selector(can_merge: bool, height: Option<u32>) -> String {
    let at_most = height.map_or(String::new(), |h| format!("[height<={h}]"));
    let file = format!("b[vcodec^=avc][acodec^=mp4a]{at_most}");
    if can_merge {
        format!("bv[vcodec^=avc]{at_most}+ba[acodec^=mp4a]/{file}")
    } else {
        file
    }
}

/// Two choices that download the very same formats (`299+140/…`).
fn same_download(a: &Choice, b: &Choice) -> bool {
    a.selector.split('/').next() == b.selector.split('/').next()
}

/// The most compatible choice (#1439): YouTube's best qualities are AV1 or VP9 with Opus sound,
/// which Premiere Pro, older TVs and some phones can't read even in an MP4. This is the tallest
/// H.264 picture the page has (SDR) with its best AAC sound (`sounds`, best first, as yt-dlp's
/// `ba` takes them; in stereo before surround), merged into an MP4; without ffmpeg, a file of
/// both that is an MP4 already. Labelled `Most compatible (H.264 + AAC) · 1080p`. None when the
/// page has no such pair: the streams are picked as they are, never converted.
fn compatible(v: &Video, can_merge: bool, sounds: &[&Format]) -> Option<Choice> {
    // The best AAC sound in stereo (or mono), what every player takes; surround (YouTube's 5.1
    // AAC beside its stereo one) only when there is no other.
    let aac_sounds = || sounds.iter().copied().filter(|a| aac(a.acodec.as_deref()));
    let sound = aac_sounds()
        .find(|a| a.channels.is_none_or(|c| c <= 2.0))
        .or_else(|| aac_sounds().next());
    let fits = |f: &&Format| {
        f.video
            && f.height.is_some()
            && f.range.is_none()
            && h264(f.vcodec.as_deref())
            && match f.audio {
                // A file of both: its own sound must be AAC, and without ffmpeg it is saved as
                // it comes.
                true => {
                    aac(f.acodec.as_deref()) && (can_merge || f.ext.eq_ignore_ascii_case("mp4"))
                }
                false => can_merge && sound.is_some(),
            }
    };
    // The tallest, then as a video line chooses among its formats: the frame rate, a picture
    // alone (merged with the AAC sound), one that comes as a file, of an exact size, the bigger.
    let f = v.formats.iter().filter(fits).max_by(|a, b| {
        a.height
            .cmp(&b.height)
            .then(more(a.fps, b.fps, 0.0))
            .then(more(a.preference, b.preference, 0.0))
            .then((!a.audio).cmp(&!b.audio))
            .then((!a.hls).cmp(&!b.hls))
            .then((a.size.is_some() && !a.approx).cmp(&(b.size.is_some() && !b.approx)))
            .then(a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)))
            .then(more(a.tbr, b.tbr, 0.0))
            .then(b.id.cmp(&a.id))
    })?;
    let h = f.height?;
    let sound = sound.filter(|_| !f.audio);
    let exact = match sound {
        Some(a) => (plain_id(&f.id) && plain_id(&a.id)).then(|| format!("{}+{}", f.id, a.id)),
        None => plain_id(&f.id).then(|| f.id.clone()),
    };
    let near = compatible_selector(can_merge, Some(h));
    Some(Choice {
        label: format!("{COMPATIBLE} · {h}p"),
        selector: exact
            .as_ref()
            .map_or_else(|| near.clone(), |e| format!("{e}/{near}")),
        ext: "mp4".into(),
        // As for the other lines: the most a u64 holds, never past it.
        size: f
            .size
            .map(|s| s.saturating_add(sound.and_then(|a| a.size).unwrap_or(0))),
        approx: f.approx || exact.is_none() || sound.is_some_and(|a| a.approx || a.size.is_none()),
        height: Some(h),
        fps: f.fps.map(|x| x.round() as u32).filter(|x| *x > 0),
        codec: Some("H.264".into()),
        range: None,
        kbps: None,
        language: None,
    })
}

/// The choices, best first: the video lines ([`videos`]), the most compatible one second
/// ([`compatible`], #1439), files known only by their type, then the sound: as the site has it
/// (each type it comes in), and converted to MP3, Opus or FLAC.
pub fn choices(v: &Video, can_merge: bool) -> Vec<Choice> {
    let sounds = sounds(v, can_merge);
    let best_audio = sounds.first().copied();
    let mut out = videos(v, can_merge, best_audio);
    // The one that plays everywhere (#1439), right after the best; not twice when the best is
    // that very download (a site whose every video is H.264 with AAC).
    if let Some(c) = compatible(v, can_merge, &sounds)
        && !out.first().is_some_and(|best| same_download(best, &c))
    {
        out.insert(1.min(out.len()), c);
    }
    // Files whose resolution isn't known (generic sites, a stream's variants with a bitrate
    // only): offered by type, and by bitrate when there are several, best first. Audio
    // containers, and streams with no video codec named, aren't videos.
    let mut plain: Vec<&Format> = v
        .formats
        .iter()
        .filter(|f| f.video && f.audio && f.height.is_none() && !audio_container(&f.ext))
        .collect();
    plain.sort_by(|a, b| b.tbr.unwrap_or(0.0).total_cmp(&a.tbr.unwrap_or(0.0)));
    let several = plain.len() > 1;
    let mut labels = std::collections::HashSet::new();
    for f in plain {
        let label = match f.tbr.filter(|_| several) {
            Some(kbps) => format!("{} {} kbps", f.ext.to_uppercase(), kbps.round()),
            None => f.ext.to_uppercase(),
        };
        // Twins (the same type and rate under two IDs) once.
        if !labels.insert(label.clone()) {
            continue;
        }
        out.push(Choice {
            label,
            selector: f.id.clone(),
            ext: f.ext.clone(),
            size: f.size,
            approx: f.approx,
            ..Default::default()
        });
    }
    // The sound as the site has it (#70), each type it comes in once (YouTube's Opus in WEBM,
    // AAC in M4A), the best first: that very format, else the best sound (`ba`).
    // Without ffmpeg an HLS sound only when no other comes; one of no known size only when
    // none has one (YouTube's HLS sounds beside its files).
    let files = !can_merge && sounds.iter().any(|a| !a.hls);
    let sized = sounds.iter().any(|a| a.size.is_some());
    let mut types = std::collections::HashSet::new();
    for a in sounds
        .iter()
        .filter(|a| !(files && a.hls) && !(sized && a.size.is_none()))
    {
        if !types.insert(a.ext.to_ascii_lowercase()) {
            continue;
        }
        out.push(Choice {
            // The app shows it in its language (videodlg::choice_label): the site's own file,
            // not converted (#70).
            label: format!("{AUDIO_ORIGINAL} {}", a.ext.to_uppercase()),
            selector: if plain_id(&a.id) {
                format!("{}/ba", a.id)
            } else {
                "ba".into()
            },
            ext: a.ext.clone(),
            size: a.size,
            approx: a.approx || !plain_id(&a.id),
            kbps: a
                .tbr
                .filter(|t| t.is_finite() && *t > 0.0)
                .map(|t| t.round() as u32),
            ..Default::default()
        });
    }
    // MP3, converted by ffmpeg from the best sound (#32): its best variable bitrate, then each
    // constant one. Sizes from the duration (a variable one's is about 245 kbit/s).
    let has_audio = v.formats.iter().any(|f| f.audio);
    if can_merge && has_audio {
        let size = |kbps: u32| v.duration.map(|s| (s * f64::from(kbps) * 125.0) as u64);
        out.push(Choice {
            label: format!("{AUDIO_ONLY} MP3 VBR"),
            selector: format!("{MP3}0"),
            ext: "mp3".into(),
            size: size(245),
            approx: true,
            ..Default::default()
        });
        for kbps in MP3_RATES {
            out.push(Choice {
                label: format!("{AUDIO_ONLY} MP3 {kbps} kbps"),
                selector: format!("{MP3}{kbps}"),
                ext: "mp3".into(),
                size: size(kbps),
                approx: true,
                kbps: Some(kbps),
                ..Default::default()
            });
        }
        // Opus (#70): about the size of the best sound when that is Opus already (it is only
        // moved into an .opus file), else of a 160 kbit/s encoding.
        let opus_size = best_audio
            .filter(|a| a.ext.eq_ignore_ascii_case("webm") || a.ext.eq_ignore_ascii_case("opus"))
            .and_then(|a| a.size)
            .or_else(|| size(160));
        out.push(Choice {
            label: format!("{AUDIO_ONLY} OPUS"),
            selector: OPUS.into(),
            ext: "opus".into(),
            size: opus_size,
            approx: true,
            ..Default::default()
        });
        // FLAC (#70): lossless from a lossy source, about 900 kbit/s for 48 kHz stereo.
        out.push(Choice {
            label: format!("{AUDIO_ONLY} FLAC"),
            selector: FLAC.into(),
            ext: "flac".into(),
            size: size(900),
            approx: true,
            ..Default::default()
        });
    }
    out
}

/// One of the languages a video's sound comes in (#1961).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundLanguage {
    /// yt-dlp's code (`en`, `de`, `pt-BR`, `en-desc` for an audio description).
    pub code: String,
    /// The video's own sound, the one it was made with; the others are dubbed.
    pub original: bool,
}

/// The languages video `v`'s sound comes in, the original first, then the others by code; none
/// when the page names fewer than two (a video in one language looks as before). The original is
/// the one a site ranks above the others (`language_preference`: YouTube's original above its
/// dubs); else the language the page says the video is in, when one of its sounds is (YouTube's
/// can be a dub's: it is the language of the file yt-dlp picked); else the sound yt-dlp picks by
/// default (an HLS stream's `DEFAULT=YES`). A page that tells none of these has no original
/// marked, and comes with its first.
pub fn sound_languages(v: &Video) -> Vec<SoundLanguage> {
    let mut codes: Vec<&str> = Vec::new();
    let ranked = sounds(v, true);
    for f in &ranked {
        if let Some(code) = f.language.as_deref()
            && !codes.contains(&code)
        {
            codes.push(code);
        }
    }
    // A file with picture and sound names its language less exactly (YouTube's `en` beside the
    // original's `en-US`): no language of its own when a sound alone already speaks it.
    for f in v.formats.iter().filter(|f| f.audio && f.video) {
        if let Some(code) = f.language.as_deref()
            && !codes
                .iter()
                .any(|c| base_language(c) == base_language(code))
        {
            codes.push(code);
        }
    }
    if codes.len() < 2 {
        return Vec::new();
    }
    let spoken = v.language.as_deref();
    let with_sound = |f: &&Format| f.audio && f.language.is_some();
    // The one sound a site ranks above every other language's.
    let ranked_first = || {
        let top = v
            .formats
            .iter()
            .filter(with_sound)
            .filter_map(|f| f.language_preference)
            .fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))))?;
        let mut langs = v
            .formats
            .iter()
            .filter(with_sound)
            .filter(|f| f.language_preference == Some(top))
            .filter_map(|f| f.language.as_deref());
        let first = langs.next()?;
        let others =
            v.formats.iter().filter(with_sound).any(|f| {
                f.language.as_deref() != Some(first) && f.language_preference != Some(top)
            });
        (langs.all(|l| l == first) && others).then_some(first)
    };
    // The sound of yt-dlp's own pick.
    let picked = || {
        v.formats
            .iter()
            .filter(with_sound)
            .find(|f| v.picked.contains(&f.id))
            .and_then(|f| f.language.as_deref())
    };
    let original = ranked_first()
        .or_else(|| spoken.and_then(|s| codes.iter().copied().find(|c| c.eq_ignore_ascii_case(s))))
        .or_else(|| {
            let s = base_language(spoken?);
            codes.iter().copied().find(|c| base_language(c) == s)
        })
        .or_else(picked)
        .map(str::to_owned);
    let mut out: Vec<SoundLanguage> = codes
        .into_iter()
        .map(|code| SoundLanguage {
            original: original.as_deref() == Some(code),
            code: code.to_owned(),
        })
        .collect();
    out.sort_by(|a, b| b.original.cmp(&a.original).then(a.code.cmp(&b.code)));
    out
}

/// The language among `languages` that `wanted` asks for (#1961: Options' preferred one): that
/// very code, else one of its language (`pt` for `pt-BR`, `pt-BR` for `pt`), the first listed.
pub fn pick_language<'a>(
    languages: &'a [SoundLanguage],
    wanted: &str,
) -> Option<&'a SoundLanguage> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    languages
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(wanted))
        .or_else(|| {
            let base = base_language(wanted);
            languages.iter().find(|l| base_language(&l.code) == base)
        })
}

/// [`choices`] with the sound in `language` (#1961), one of [`sound_languages`] (the original
/// when none, or one the page doesn't have): each line sized with that language's sound and
/// downloading it, merged with the picture; a video carrying a sound of another language is left
/// out. Each says its language ([`Choice::language`]). A page with one language: its [`choices`].
pub fn choices_in(v: &Video, can_merge: bool, language: Option<&str>) -> Vec<Choice> {
    let languages = sound_languages(v);
    let Some(lang) = language
        .and_then(|l| languages.iter().find(|s| s.code == l))
        .or_else(|| languages.first())
        .map(|l| l.code.clone())
    else {
        return choices(v, can_merge);
    };
    let Some(filter) = language_filter(&lang, false) else {
        return choices(v, can_merge);
    };
    let mut only = v.clone();
    only.formats
        .retain(|f| !f.audio || f.language.as_deref() == Some(lang.as_str()));
    choices(&only, can_merge)
        .into_iter()
        .map(|mut c| {
            c.selector = with_language(&c.selector, &filter);
            c.language = Some(lang.clone());
            c
        })
        .collect()
}

/// The choices of one list for every language (#1961: the browser's quality menu): those in
/// `preferred` when the page has it (Options' sound language, [`pick_language`]), else the
/// original's; then, after that language's sounds as the site has them, each other language's
/// best such sound. A page with one language: its [`choices`].
pub fn choices_by_language(v: &Video, can_merge: bool, preferred: Option<&str>) -> Vec<Choice> {
    let languages = sound_languages(v);
    let Some(first) = preferred
        .and_then(|p| pick_language(&languages, p))
        .or_else(|| languages.first())
    else {
        return choices(v, can_merge);
    };
    let mut out = choices_in(v, can_merge, Some(&first.code));
    let after = out
        .iter()
        .rposition(|c| original_sound(&c.selector))
        .map_or(out.len(), |i| i + 1);
    let others: Vec<Choice> = languages
        .iter()
        .filter(|l| l.code != first.code)
        .filter_map(|l| {
            choices_in(v, can_merge, Some(&l.code))
                .into_iter()
                .find(|c| original_sound(&c.selector))
        })
        .collect();
    out.splice(after..after, others);
    out
}

/// The choice [`pick`] made among a video's [`choices`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked<'a> {
    /// Its place in the list, and the choice.
    pub index: usize,
    pub choice: &'a Choice,
    /// The height asked for, when the page doesn't offer it and this is the nearest (#1240).
    pub instead_of: Option<u32>,
}

/// The choice to download among `choices` (best first, as [`choices`] makes them): without a
/// height, the first, the one Download video starts on; with one, the best line of that height,
/// else of the nearest height below it, else of the nearest above (a page whose every video is
/// bigger), as the download falls back to the nearest quality below once it runs (#94). The
/// window and the command line choose with it (#1240). None when nothing is listed, or a height is
/// asked of a page with no video of a known height.
pub fn pick(choices: &[Choice], height: Option<u32>) -> Option<Picked<'_>> {
    let Some(want) = height else {
        return choices.first().map(|choice| Picked {
            index: 0,
            choice,
            instead_of: None,
        });
    };
    // The most compatible line (#1439) is a codec's choice, not a height's.
    let videos = || {
        choices
            .iter()
            .enumerate()
            .filter(|(_, c)| !is_compatible(c))
            .filter_map(|(i, c)| Some((i, c, c.height?)))
    };
    // The videos come highest first: the first at or below the height is the nearest below,
    // the last above it the nearest above.
    let (index, choice, got) = videos().find(|(_, _, h)| *h <= want).or_else(|| {
        let lowest = videos().map(|(_, _, h)| h).min()?;
        videos().find(|(_, _, h)| *h == lowest)
    })?;
    Some(Picked {
        index,
        choice,
        instead_of: (got != want).then_some(want),
    })
}

#[cfg(test)]
#[path = "resolve/tests/tests.rs"]
mod tests;
