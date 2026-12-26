//! What FFmpeg is told: to look at a file, to get it ready for cutting, and to make the finished video. Names without a
//! folder lie in the folder in which it works.

use crate::cut::{Clip, Cut, File, Kind, Look, Place, Scene, Size};
use crate::lines::shown;
use crate::time::Ms;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub type Args = Vec<OsString>;

/// The sound of a file as plain numbers, for finding pauses and for writing down the words.
pub const SOUND: &str = "sound.pcm";
pub const SCENES: &str = "scenes.txt";
pub const SHEET: &str = "sheet.jpg";
/// Stills from the whole length of a video in one row, for the timeline.
pub const STRIP: &str = "strip.jpg";
pub const TITLES: &str = "titles.ass";
pub const PARTS: &str = "parts.txt";
/// Numbers a second in the sound of a film. Every rate of pictures divides it.
const RATE: u64 = 48_000;
/// Lines of the small copy that the window plays.
const SMALL: u32 = 540;
/// So different two pictures have to be for a cut.
const CUT: f64 = 0.3;
/// A file has no more scenes than this, and in a long one without cuts a new one begins after a while.
const MOST_SCENES: Ms = 60;
const SHORTEST_SCENE: Ms = 1_000;
const LONGEST_SCENE: Ms = 20_000;
/// A still for every second, but no more than this in one row, and so many points high.
const ROW: Ms = 100;
const ROW_HIGH: u32 = 54;
/// Scenes on one sheet, and stills of each.
pub const ROWS: usize = 4;
const STILLS: usize = 3;
/// The font of titles and subtitles. Every Windows and every Mac has it, and takes others for signs that it lacks.
pub const FONT: &str = "Arial";
/// Height of a line in this font, measured in the size of its letters.
const LINE: f64 = 1.149;

/// How large words are and how far from the border, in shares of the film. The window draws them in the same way.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Layout {
    pub font: &'static str,
    /// Of its shorter side.
    pub small: f64,
    pub normal: f64,
    pub large: f64,
    /// A second language below the first one, compared with that.
    pub second: f64,
    /// Of its width.
    pub side: f64,
    /// Of its height. On a telephone buttons lie over the upper and the lower end of a tall film.
    pub edge: f64,
    pub edge_of_tall: f64,
}

pub const LAYOUT: Layout = Layout {
    font: FONT,
    small: 0.036,
    normal: 0.05,
    large: 0.088,
    second: 0.8,
    side: 0.06,
    edge: 0.055,
    edge_of_tall: 0.16,
};

fn words(text: &str) -> Args {
    text.split_whitespace().map(OsString::from).collect()
}

/// What FFmpeg may take a file for, whatever its name says: videos, pictures and sounds. It also knows lists that name other
/// files. A list with the name of a video could show any file of this computer in the film.
const FORMATS: &str = "mov,matroska,avi,asf,flv,mpeg,mpegts,mpegvideo,m4v,h264,hevc,ogg,mxf,dv,image2,png_pipe,apng,jpeg_pipe,webp_pipe,bmp_pipe,tiff_pipe,gif,gif_pipe,mp3,wav,w64,aac,flac,aiff,caf,ac3,eac3,amr";

/// Nothing is ever fetched from a network.
fn input(args: &mut Args, path: &Path) {
    args.extend(words(&format!("-format_whitelist {FORMATS} -protocol_whitelist file,crypto,data -i")));
    let mut whole = OsString::from("file:");
    whole.push(path);
    args.push(whole);
}

fn seconds(t: Ms) -> String {
    format!("{}.{:03}", t / 1_000, t % 1_000)
}

/// Asks ffprobe what a file holds.
pub fn probe(path: &Path) -> Args {
    let mut out = words(
        "-v error -of json -show_entries stream=codec_type,codec_name,width,height,avg_frame_rate,sample_aspect_ratio,color_transfer:stream_disposition=attached_pic:stream_side_data=rotation:format=duration,format_name",
    );
    input(&mut out, path);
    out
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Found {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stream {
    codec_type: String,
    width: u32,
    height: u32,
    avg_frame_rate: String,
    sample_aspect_ratio: String,
    color_transfer: String,
    disposition: Disposition,
    side_data_list: Vec<Side>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disposition {
    attached_pic: u8,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Side {
    rotation: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Format {
    duration: String,
    format_name: String,
}

/// "30000/1001", also with a colon.
fn share(text: &str) -> Option<f64> {
    let (a, b) = text.split_once(['/', ':'])?;
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (a > 0.0 && b > 0.0).then(|| a / b)
}

/// What the answer of ffprobe says about a file.
pub fn read_probe(name: &str, answer: &str) -> Result<File, String> {
    let cannot = || format!("{name} cannot be read as a video, a picture or a sound.");
    // Whatever a program says before its answer does not belong to it.
    let answer = answer.find('{').map_or("", |at| &answer[at..]);
    let found: Found = serde_json::from_str(answer).map_err(|_| cannot())?;
    let sound = found.streams.iter().any(|s| s.codec_type == "audio");
    let seen = found
        .streams
        .iter()
        .find(|s| s.codec_type == "video" && s.disposition.attached_pic == 0 && s.width > 0 && s.height > 0);
    let long = found
        .format
        .duration
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0)
        .map_or(0, crate::time::from_seconds);
    let mut out = File { name: name.into(), long, sound, ..Default::default() };
    let still = ["image2", "_pipe"].iter().any(|k| found.format.format_name.contains(k));
    match seen {
        Some(s) => {
            // Some cameras write pictures whose points are not square.
            let wide = (f64::from(s.width) * share(&s.sample_aspect_ratio).unwrap_or(1.0)).round() as u32;
            let turned = s.side_data_list.iter().any(|d| (d.rotation.abs() % 180.0 - 90.0).abs() < 1.0);
            (out.width, out.height) = if turned { (s.height, wide) } else { (wide, s.height) };
            out.fps = share(&s.avg_frame_rate).unwrap_or(30.0).clamp(1.0, 240.0);
            out.bright = ["smpte2084", "arib-std-b67"].contains(&s.color_transfer.as_str());
            if still && !sound {
                (out.kind, out.long, out.fps) = (Kind::Picture, 0, 0.0);
            }
        }
        None if sound => out.kind = Kind::Sound,
        None => return Err(cannot()),
    }
    if out.kind != Kind::Picture && out.long <= 0 {
        return Err(format!(
            "{name} does not say how long it is, so it cannot be cut. Save it as MP4 with another program first."
        ));
    }
    Ok(out)
}

/// What every order begins with.
fn begin() -> Args {
    words("-hide_banner -nostdin -y -loglevel error -nostats -stats_period 0.5 -progress pipe:1")
}

/// Brings colours for a bright screen down to what every screen shows.
const TONE: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p,";

fn tone(file: &File) -> &'static str {
    if file.bright { TONE } else { "" }
}

/// The file that the window plays instead of the original.
pub fn small_copy(kind: Kind) -> &'static str {
    match kind {
        Kind::Video => "preview.mp4",
        Kind::Picture => "preview.jpg",
        Kind::Sound => "preview.m4a",
    }
}

/// How many stills stand in the row of a video of this length.
pub fn stills(long: Ms) -> Ms {
    (long / 1_000).clamp(1, ROW)
}

/// Everything that is read out of a file once: a small copy that can be played from every moment on, its sound as numbers,
/// where its scenes change, and stills for the timeline.
pub fn prepare(path: &Path, file: &File) -> Args {
    let mut out = begin();
    input(&mut out, path);
    let copy = small_copy(file.kind);
    if file.kind == Kind::Picture {
        out.extend(words("-vf scale=w=min(1920\\,iw):h=-2,format=yuvj420p -frames:v 1 -update 1 -q:v 3"));
        out.push(copy.into());
        return out;
    }
    let even = "-af aresample=async=1:first_pts=0";
    let mut fps = file.fps;
    while fps > 31.0 {
        fps /= 2.0;
    }
    if file.kind == Kind::Video {
        // What looks for new scenes ends inside the filter: an output that gets no picture, because there is only one scene, would
        // make FFmpeg fail.
        let size = if file.height > file.width { format!("{SMALL}:-2") } else { format!("-2:{SMALL}") };
        let row = stills(file.long);
        let filter = format!(
            "[0:V:0]{}fps={fps:.3},scale={size},setsar=1,format=yuv420p,split=3[small][look][far];[look]scale=192:-2,select=gt(scene\\,{CUT}),metadata=print:file={SCENES},nullsink;[far]fps={}/{},scale=-2:{ROW_HIGH},tile={row}x1,format=yuvj420p[row]",
            tone(file),
            row * 1_000,
            file.long.max(1)
        );
        out.extend(["-filter_complex".into(), filter.into(), "-map".into(), "[small]".into()]);
    }
    if file.sound {
        out.extend(words(&format!("-map 0:a:0 {even} -c:a aac -b:a 128k -ac 2 -ar 48000")));
    }
    if file.kind == Kind::Video {
        // A picture that stands by itself every half second, so that a jump takes no time.
        out.extend(words(&format!("-c:v libx264 -preset veryfast -crf 25 -g {}", ((fps / 2.0).round() as u32).max(1))));
    }
    out.extend(words("-movflags +faststart"));
    out.push(copy.into());
    if file.sound {
        out.extend(words(&format!("-map 0:a:0 {even} -ac 1 -ar {} -f s16le", crate::loud::RATE)));
        out.push(SOUND.into());
    }
    if file.kind == Kind::Video {
        out.extend(words("-map [row] -frames:v 1 -update 1 -q:v 5"));
        out.push(STRIP.into());
    }
    out
}

/// How far it is: "out_time_us=1234567".
pub fn progress(line: &str) -> Option<Ms> {
    line.trim().strip_prefix("out_time_us=")?.parse::<i64>().ok().map(|us| (us / 1_000).max(0))
}

/// The scenes of a file. "frame:3 pts:421 pts_time:14.03" stands where one begins.
pub fn read_scenes(text: &str, long: Ms) -> Vec<Scene> {
    let times = text
        .lines()
        .filter_map(|l| l.split_whitespace().find_map(|w| w.strip_prefix("pts_time:"))?.parse::<f64>().ok());
    let least = SHORTEST_SCENE.max(long / MOST_SCENES);
    let mut borders = vec![0];
    for t in times.map(crate::time::from_seconds).chain([long]) {
        let last = borders[borders.len() - 1];
        if t == long && t - last < least && borders.len() > 1 {
            borders.pop();
        } else if t < long && (t - last < least || long - t < least) {
            continue;
        }
        borders.push(t);
    }
    let mut out = Vec::new();
    for pair in borders.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let longest = LONGEST_SCENE.max(least * 2);
        let parts = ((to - from + longest - 1) / longest).max(1);
        out.extend((0..parts).map(|n| Scene {
            from: from + (to - from) * n / parts,
            to: from + (to - from) * (n + 1) / parts,
            ..Default::default()
        }));
    }
    out
}

/// One picture with a row of stills for each of these scenes, cut out of the small copy.
pub fn sheet(scenes: &[Scene]) -> Args {
    let mut out = begin();
    let mut filter = String::new();
    let rows = scenes.len().min(ROWS);
    for (n, scene) in scenes.iter().take(ROWS).enumerate() {
        for k in 0..STILLS {
            // Not the very first and last picture: between two scenes one often sees both.
            let at = scene.from + (scene.to - scene.from) * (2 * k as Ms + 1) / (2 * STILLS as Ms);
            out.extend(["-ss".into(), seconds(at).into(), "-i".into(), small_copy(Kind::Video).into()]);
            let _ = write!(
                filter,
                "[{}:v]trim=end_frame=1,scale=320:320:force_original_aspect_ratio=decrease,pad=iw+8:ih+8:4:4:white[s{n}{k}];",
                n * STILLS + k
            );
        }
        let all: String = (0..STILLS).map(|k| format!("[s{n}{k}]")).collect();
        let _ = write!(filter, "{all}hstack={STILLS}[r{n}];");
    }
    let all: String = (0..rows).map(|n| format!("[r{n}]")).collect();
    let _ = write!(filter, "{all}{}", if rows > 1 { format!("vstack={rows}") } else { "null".into() });
    out.extend(["-filter_complex".into(), filter.into()]);
    out.extend(words("-frames:v 1 -update 1 -q:v 4"));
    out.push(SHEET.into());
    out
}

/// What a model says about a sheet: "2: A dog runs on the beach | 70" for each row.
pub fn read_seen(text: &str, rows: usize) -> Vec<(String, Option<u32>)> {
    let mut out = vec![(String::new(), None); rows];
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '#', ' ']);
        let line = line.strip_prefix("Row ").or(line.strip_prefix("row ")).unwrap_or(line);
        let digits = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(line.len());
        let Some(n) = line[..digits].parse::<usize>().ok().filter(|n| (1..=rows).contains(n)) else { continue };
        let rest = line[digits..].trim_start_matches(['*', ':', '.', ')', '|', ' ']);
        let (seen, focus) = rest.rsplit_once('|').unwrap_or((rest, ""));
        let number: String = focus.chars().filter(char::is_ascii_digit).collect();
        let seen = seen.trim().trim_end_matches('|').trim();
        if !seen.is_empty() && out[n - 1].0.is_empty() {
            out[n - 1] = (seen.into(), number.parse().ok().filter(|f| *f <= 100));
        }
    }
    out
}

/// How the finished video is made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quality {
    /// Points along its shorter side.
    pub lines: u32,
    /// As x264 counts it: smaller is better and larger to store.
    pub crf: u32,
    pub preset: String,
}

impl Default for Quality {
    fn default() -> Self {
        Self { lines: 1_080, crf: 20, preset: "medium".into() }
    }
}

pub const LINES: [u32; 4] = [720, 1_080, 1_440, 2_160];
pub const PRESETS: [&str; 5] = ["veryfast", "fast", "medium", "slow", "slower"];

impl Quality {
    pub fn check(&self) -> Result<(), String> {
        if !LINES.contains(&self.lines) || !PRESETS.contains(&self.preset.as_str()) || !(10..=40).contains(&self.crf) {
            return Err("A video cannot be made in this quality.".into());
        }
        Ok(())
    }
}

/// Makes a video of a film: every clip by itself, then all of them one after the other with the sounds under them. So a
/// film of a hundred clips needs no more memory than one of two.
pub struct Render<'a> {
    pub cut: &'a Cut,
    pub files: &'a [File],
    /// The originals, in the same order.
    pub paths: &'a [PathBuf],
    pub quality: &'a Quality,
}

impl Render<'_> {
    pub fn size(&self) -> (u32, u32) {
        let short = f64::from(self.cut.width.min(self.cut.height).max(2));
        let scale = |n: u32| ((f64::from(n) * f64::from(self.quality.lines) / short / 2.0).round() as u32).max(1) * 2;
        (scale(self.cut.width), scale(self.cut.height))
    }
    /// The first picture of each clip, and how many it has. The borders are counted from the beginning of the film, so
    /// nothing adds up.
    pub fn pictures(&self) -> Vec<(u64, u64)> {
        let number = |t: Ms| ((t * Ms::from(self.cut.fps) + 500) / 1_000) as u64;
        let starts = self.cut.starts();
        starts.iter().zip(&self.cut.clips).map(|(s, c)| (number(*s), number(s + c.long()) - number(*s))).collect()
    }
    fn file(&self, letter: &str) -> Result<(&File, &Path), String> {
        let n = self
            .files
            .iter()
            .position(|f| f.letter == letter)
            .ok_or_else(|| format!("The file {letter} is no longer there."))?;
        Ok((&self.files[n], &self.paths[n]))
    }
    pub fn part(n: usize) -> String {
        format!("part-{n:04}.nut")
    }

    /// One clip with everything that stands over it.
    pub fn clip(&self, n: usize) -> Result<Args, String> {
        let clip = &self.cut.clips[n];
        let (file, path) = self.file(&clip.file)?;
        let (first, count) = self.pictures()[n];
        let fps = u64::from(self.cut.fps);
        let mut out = begin();
        if file.kind == Kind::Picture {
            out.extend(words(&format!("-loop 1 -framerate {fps} -t {}", seconds(clip.long() + 500))));
        } else {
            out.extend(words(&format!("-ss {} -t {}", seconds(clip.from), seconds(clip.long() + 500))));
        }
        input(&mut out, path);
        let speaks = file.sound && clip.volume > 0;
        if !speaks {
            out.extend(words(&format!("-f lavfi -i anullsrc=r={RATE}:cl=stereo")));
        }
        let over = if self.is_written_over(n) {
            let start = first as f64 / fps as f64;
            format!(",setpts=PTS+{start:.6}/TB,ass={TITLES},setpts=PTS-{start:.6}/TB")
        } else {
            String::new()
        };
        let samples = count * RATE / fps;
        let ends = samples as f64 / RATE as f64;
        // So short that nobody hears it, and long enough that a cut in the middle of a sound does not click.
        let fade = (ends / 4.0).min(0.008);
        let heard = if speaks {
            format!(
                "[0:a:0]aresample={RATE}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={:.2},afade=t=in:d={fade:.4},apad,atrim=end_sample={samples},afade=t=out:st={:.4}:d={fade:.4}[a]",
                f64::from(clip.volume) / 100.0,
                ends - fade
            )
        } else {
            format!("[1:a]atrim=end_sample={samples}[a]")
        };
        let filter = format!(
            "[0:V:0]{}fps={fps}:start_time=0,{},setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration=2,trim=end_frame={count}{over}[v];{heard}",
            tone(file),
            self.view(clip, file)
        );
        out.extend(["-filter_complex".into(), filter.into()]);
        let (crf, preset) = (self.quality.crf, &self.quality.preset);
        out.extend(words(&format!(
            "-map [v] -map [a] -c:v libx264 -preset {preset} -crf {crf} -pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 -c:a pcm_s16le"
        )));
        out.push(Self::part(n).into());
        Ok(out)
    }

    /// What is seen of a file: all of it, or as much as fills the film.
    fn view(&self, clip: &Clip, file: &File) -> String {
        let (w, h) = self.size();
        if clip.whole {
            let (sw, sh) = (w / 16 * 2, h / 16 * 2);
            return format!(
                "split[back][front];[back]scale={sw}:{sh}:force_original_aspect_ratio=increase,crop={sw}:{sh},gblur=sigma=5,scale={w}:{h}:flags=bicubic,eq=brightness=-0.06[blurred];[front]scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos[sharp];[blurred][sharp]overlay=(W-w)/2:(H-h)/2"
            );
        }
        // Where the main thing is may change with every scene.
        let mut at = String::new();
        let mut open = 0;
        let scenes: Vec<(Ms, u32)> = match clip.focus {
            Some(focus) => vec![(clip.to, focus)],
            None => file
                .scenes
                .iter()
                .filter(|s| s.from < clip.to && s.to > clip.from)
                .map(|s| (s.to, s.focus.unwrap_or(50)))
                .collect(),
        };
        for (n, (to, focus)) in scenes.iter().enumerate() {
            let x = f64::from(*focus) / 100.0;
            if n + 1 == scenes.len() || scenes[n + 1..].iter().all(|s| s.1 == *focus) {
                let _ = write!(at, "{x:.2}");
                break;
            }
            let _ = write!(at, "if(lt(t\\,{})\\,{x:.2}\\,", seconds(to - clip.from));
            open += 1;
        }
        if at.is_empty() {
            at.push_str("0.50");
        }
        at.push_str(&")".repeat(open));
        format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h}:clip(iw*{at}-ow/2\\,0\\,iw-ow):(ih-oh)/2"
        )
    }

    fn is_written_over(&self, n: usize) -> bool {
        let start = self.cut.starts()[n];
        let end = start + self.cut.clips[n].long();
        let titles = self.cut.titles.iter().any(|t| t.from < end && t.to > start);
        titles || shown(self.cut, self.files, &self.cut.subtitles.show).iter().any(|s| s.from < end && s.to > start)
    }

    /// The parts in their order, for joining them without making the pictures anew.
    pub fn parts(&self) -> String {
        let mut out = "ffconcat version 1.0\n".to_string();
        for (n, (_, count)) in self.pictures().iter().enumerate().filter(|(_, p)| p.1 > 0) {
            let _ = writeln!(out, "file {}\nduration {:.6}", Self::part(n), *count as f64 / f64::from(self.cut.fps));
        }
        out
    }

    /// Joins the parts and puts the sounds under them.
    pub fn finish(&self, title: &str, name: &Path) -> Result<Args, String> {
        let mut out = begin();
        out.extend(words(&format!("-f concat -safe 0 -i {PARTS}")));
        let mut filter = String::new();
        let mut mixed = "[0:a]".to_string();
        let sounds: Vec<_> =
            self.cut.sounds.iter().filter(|s| s.volume > 0 && self.cut.heard(s, self.files) > 0).collect();
        for (n, s) in sounds.iter().enumerate() {
            let (_, path) = self.file(&s.file)?;
            let long = self.cut.heard(s, self.files);
            out.extend(words(&format!("-ss {} -t {}", seconds(s.from), seconds(long))));
            input(&mut out, path);
            let fade = s.fade.clamp(10, long.max(10));
            let _ = write!(
                filter,
                "[{0}:a:0]aresample={RATE}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={1:.2},afade=t=out:st={2}:d={3},adelay={4}:all=1[s{0}];",
                n + 1,
                f64::from(s.volume) / 100.0,
                seconds((long - fade).max(0)),
                seconds(fade),
                s.at
            );
            let _ = write!(mixed, "[s{}]", n + 1);
        }
        if !sounds.is_empty() || self.cut.clips.iter().any(|c| c.volume > 100) {
            let mix = if sounds.is_empty() {
                String::new()
            } else {
                format!("amix=inputs={}:duration=first:normalize=0,", sounds.len() + 1)
            };
            let _ = write!(filter, "{mixed}{mix}alimiter=limit=0.97:level=0[a]");
            out.extend(["-filter_complex".into(), filter.into()]);
            out.extend(words("-map 0:v -map [a]"));
        } else {
            out.extend(words("-map 0:v -map 0:a"));
        }
        out.extend(words("-c:v copy -c:a aac -b:a 192k -movflags +faststart -metadata"));
        out.push(format!("title={title}").into());
        out.push(name.into());
        Ok(out)
    }

    /// Titles and subtitles, for libass.
    pub fn titles(&self) -> String {
        let (w, h) = (f64::from(self.cut.width), f64::from(self.cut.height));
        let short = w.min(h);
        let side = (w * LAYOUT.side).round();
        let edge = (h * if h > w * 1.2 { LAYOUT.edge_of_tall } else { LAYOUT.edge }).round();
        let em = |size: Size| {
            short
                * match size {
                    Size::Small => LAYOUT.small,
                    Size::Normal => LAYOUT.normal,
                    Size::Large => LAYOUT.large,
                }
        };
        let style = |name: &str, place: Place, size: Size, look: Look, colour: &str| {
            let at = match place {
                Place::Bottom => 2,
                Place::Middle => 5,
                Place::Top => 8,
            };
            // The border of letters, or the room between them and the edge of their box.
            let (border, line) = if look == Look::Box { (3, em(size) * 0.22) } else { (1, em(size) * 0.07) };
            let behind = if look == Look::Box { "&H40101010" } else { "&H20101010" };
            let digits = colour.trim_start_matches('#');
            let part = |n: usize| digits.get(n..n + 2).unwrap_or("ff").to_uppercase();
            let letters = format!("&H00{}{}{}", part(4), part(2), part(0));
            format!(
                "Style: {name},{FONT},{:.1},{letters},{letters},{behind},{behind},-1,0,0,0,100,100,0,0,{border},{line:.1},0,{at},{side},{side},{edge},1\n",
                em(size) * LINE
            )
        };
        let mut styles = String::new();
        let mut events = String::new();
        let mut event = |layer: u32, name: &str, from: Ms, to: Ms, text: &str| {
            let _ = writeln!(events, "Dialogue: {layer},{},{},{name},,0,0,0,,{text}", moment(from), moment(to));
        };
        for t in &self.cut.titles {
            styles.push_str(&style(&t.id, t.place, t.size, t.look, &t.colour));
            event(1, &t.id, t.from, t.to, &harmless(&t.text));
        }
        let s = &self.cut.subtitles;
        styles.push_str(&style("lines", s.place, s.size, s.look, &s.colour));
        for line in shown(self.cut, self.files, &s.show) {
            let mut text = String::new();
            for (n, says) in line.says.iter().enumerate().filter(|(_, t)| !t.trim().is_empty()) {
                if !text.is_empty() {
                    text.push_str("\\N");
                }
                if n > 0 {
                    let _ = write!(text, "{{\\b0\\fs{:.1}}}", em(s.size) * LINE * LAYOUT.second);
                }
                text.push_str(&harmless(says));
            }
            event(0, "lines", line.from, line.to, &text);
        }
        format!(
            "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nWrapStyle: 0\nScaledBorderAndShadow: yes\nYCbCr Matrix: TV.709\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n{styles}\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n{events}"
        )
    }
}

/// "0:01:02.35"
fn moment(t: Ms) -> String {
    let t = (t.max(0) + 5) / 10;
    format!("{}:{:02}:{:02}.{:02}", t / 360_000, t / 6_000 % 60, t / 100 % 60, t % 100)
}

/// Nothing in it is an order for libass.
fn harmless(text: &str) -> String {
    let lines: Vec<String> =
        text.lines().map(|l| l.trim().replace('\\', "/").replace('{', "(").replace('}', ")")).collect();
    lines.join("\\N")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::{Wish, apply};
    use crate::cut::tests::{cut, video};
    use serde_json::json;

    fn text(args: &Args) -> String {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_file_is_understood() {
        let read = |v: serde_json::Value| read_probe("x", &v.to_string());
        let phone = read(json!({
            "streams": [
                { "codec_type": "video", "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001", "sample_aspect_ratio": "1:1", "color_transfer": "arib-std-b67", "disposition": { "attached_pic": 0 }, "side_data_list": [{ "rotation": -90 }] },
                { "codec_type": "audio", "disposition": { "attached_pic": 0 } }, { "codec_type": "data" }
            ],
            "format": { "duration": "12.345600", "format_name": "mov,mp4,m4a,3gp,3g2,mj2" }
        })).unwrap();
        assert_eq!(
            (phone.kind, phone.width, phone.height, phone.long, phone.sound, phone.bright),
            (Kind::Video, 1_080, 1_920, 12_346, true, true)
        );
        assert!((phone.fps - 29.97).abs() < 0.01);
        let song = read(json!({ "streams": [{ "codec_type": "audio" }, { "codec_type": "video", "width": 600, "height": 600, "disposition": { "attached_pic": 1 } }], "format": { "duration": "180", "format_name": "mp3" } })).unwrap();
        assert_eq!((song.kind, song.long, song.width), (Kind::Sound, 180_000, 0), "the cover of an album is no video");
        let photo = read(json!({ "streams": [{ "codec_type": "video", "width": 4000, "height": 3000 }], "format": { "format_name": "jpeg_pipe" } })).unwrap();
        assert_eq!((photo.kind, photo.long, photo.width), (Kind::Picture, 0, 4_000));
        assert!(read(json!({ "streams": [{ "codec_type": "subtitle" }] })).unwrap_err().contains("cannot be read"));
        assert!(read(json!({ "streams": [{ "codec_type": "video", "width": 4, "height": 4 }], "format": { "format_name": "matroska,webm" } })).unwrap_err().contains("how long"));
        assert!(read_probe("x", "no json").is_err());
    }

    #[test]
    fn scenes_are_neither_too_short_nor_too_many() {
        let print = "frame:0    pts:45045   pts_time:1.5015\nlavfi.scene_score=0.61\nframe:1 pts:1 pts_time:1.9\nlavfi.scene_score=0.4\nframe:2 pts:2 pts_time:9.8\n";
        let of = |text: &str, long| read_scenes(text, long).iter().map(|s| (s.from, s.to)).collect::<Vec<_>>();
        assert_eq!(of(print, 10_000), [(0, 1_502), (1_502, 10_000)], "a flash and the last moment are no scenes");
        assert_eq!(of("", 45_000), [(0, 15_000), (15_000, 30_000), (30_000, 45_000)]);
        assert_eq!(of("", 500), [(0, 500)]);
        let many: String = (1..3_000).map(|n| format!("frame:{n} pts:0 pts_time:{n}\n")).collect();
        let all = of(&many, 3_000_000);
        assert!(all.len() <= 60 && all[0] == (0, 50_000) && all[all.len() - 1].1 == 3_000_000, "{all:?}");
    }

    #[test]
    fn what_a_model_has_seen_is_read() {
        let said = "Here are the rows:\n1: A woman talks to the camera | 45\n**2.** A dog runs | on the beach | 70%\nRow 3: Text on a wall\n4) Nothing | 400\n5: no such row | 3";
        assert_eq!(
            read_seen(said, 4),
            [
                ("A woman talks to the camera".into(), Some(45)),
                ("A dog runs | on the beach".into(), Some(70)),
                ("Text on a wall".into(), None),
                ("Nothing".into(), None)
            ]
        );
    }

    #[test]
    fn pictures_never_add_up_wrongly() {
        // A hundred clips of 1/3 of a second.
        let parts: Vec<(&str, Ms, Ms)> = (0..100).map(|n| ("a", n * 1_000, n * 1_000 + 333)).collect();
        let film = cut(&parts);
        let files = [video("a", 200_000)];
        let quality = Quality { lines: 720, ..Default::default() };
        let r = Render { cut: &film, files: &files, paths: &[PathBuf::from("a.mp4")], quality: &quality };
        let all = r.pictures();
        assert_eq!(all.iter().map(|p| p.1).sum::<u64>(), 999, "33.3 s with 30 pictures each");
        assert!(all.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0) && all.iter().all(|p| (9..=11).contains(&p.1)));
        assert_eq!(r.size(), (1_280, 720));
        let list = r.parts();
        assert!(list.starts_with("ffconcat version 1.0\nfile part-0000.nut\nduration 0.333333\n"), "{list}");
    }

    #[test]
    fn orders_say_what_the_film_says() {
        let files = [
            File {
                scenes: vec![
                    Scene { from: 0, to: 4_000, focus: Some(20), ..Default::default() },
                    Scene { from: 4_000, to: 60_000, focus: Some(80), ..Default::default() },
                ],
                ..video("a", 60_000)
            },
            File { kind: Kind::Sound, ..video("b", 90_000) },
            File { kind: Kind::Picture, sound: false, bright: false, ..video("c", 0) },
        ];
        let wishes = json!([
            { "do": "shape", "shape": "tall" }, { "do": "add", "file": "c", "whole": true },
            { "do": "title", "text": "A {big} day\\N", "from": 0, "to": 1, "colour": "#ff8000", "look": "box" },
            { "do": "sound", "file": "b", "at": 1, "from": 10, "percent": 30, "fade": 2 }
        ]);
        let film = apply(&cut(&[("a", 2_000, 6_000)]), &files, &serde_json::from_value::<Vec<Wish>>(wishes).unwrap())
            .unwrap()
            .0;
        let paths = ["/v/a.mp4", "/v/b.mp3", "/v/c.png"].map(PathBuf::from);
        let r = Render { cut: &film, files: &files, paths: &paths, quality: &Quality::default() };
        let one = text(&r.clip(0).unwrap());
        for part in [
            "-ss 2.000 -t 4.500 ",
            "-i file:/v/a.mp4 ",
            "crop=1080:1920:clip(iw*if(lt(t\\,2.000)\\,0.20\\,0.80)-ow/2\\,0\\,iw-ow)",
            "trim=end_frame=120,setpts=PTS+0.000000/TB,ass=titles.ass",
            "atrim=end_sample=192000",
            "part-0000.nut",
        ] {
            assert!(one.contains(part), "{part}: {one}");
        }
        let two = text(&r.clip(1).unwrap());
        for part in ["-loop 1 -framerate 30 -t 4.500 ", "anullsrc", "gblur", "[1:a]atrim=end_sample=192000[a]"] {
            assert!(two.contains(part), "{part}: {two}");
        }
        assert!(!two.contains("ass="), "nothing stands over it");
        let end = text(&r.finish("Day", Path::new("/out/Day.mp4")).unwrap());
        for part in [
            "-ss 10.000 -t 7.000 ",
            "volume=0.30,afade=t=out:st=5.000:d=2.000,adelay=1000:all=1[s1]",
            "[0:a][s1]amix=inputs=2:duration=first:normalize=0",
            "-c:v copy",
            "title=Day /out/Day.mp4",
        ] {
            assert!(end.contains(part), "{part}: {end}");
        }
        let titles = r.titles();
        assert!(
            titles.contains("Style: t3,Arial,109.2,&H000080FF,&H000080FF,&H40101010")
                && titles.contains(",3,20.9,0,5,65,65,307,1\n"),
            "{titles}"
        );
        assert!(titles.contains("Dialogue: 1,0:00:00.00,0:00:01.00,t3,,0,0,0,,A (big) day/N\n"), "{titles}");
        assert!(text(&prepare(Path::new("/v/a.mp4"), &files[0])).contains("[0:V:0]fps=30.000,scale=-2:540"));
        assert!(text(&prepare(Path::new("/v/b.mp3"), &files[1])).contains("-f s16le sound.pcm"));
        assert_eq!(
            (progress("out_time_us=1234567"), progress("out_time_us=N/A"), progress("fps=3")),
            (Some(1_234), None, None)
        );
    }
}
