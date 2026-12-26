//! With the real FFmpeg, by hand only: REAL_FFMPEG=/path/to/ffmpeg cargo test -p film --test real -- --ignored --nocapture

use film::cut::{Cut, File, Kind};
use film::ffmpeg::{self, Quality, Render};
use film::{Ms, Wish, apply, loud, run};
use local::server::Program;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

fn program(name: &str) -> Program {
    let exe = PathBuf::from(std::env::var("REAL_FFMPEG").expect("the path of a real FFmpeg"));
    Program { exe: exe.with_file_name(name), ..Default::default() }
}

async fn ffmpeg(folder: &Path, args: ffmpeg::Args) {
    let end = run::run(&program("ffmpeg"), args, folder, &CancellationToken::new(), &|_| {}).await;
    end.unwrap_or_else(|e| panic!("{}", e.message));
}

fn args(text: &str) -> ffmpeg::Args {
    text.split(' ').map(Into::into).collect()
}

async fn look_at(folder: &Path, path: &Path, letter: &str) -> File {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let answer =
        run::ask(&program("ffprobe"), ffmpeg::probe(path), folder).await.unwrap_or_else(|e| panic!("{}", e.message));
    File { letter: letter.into(), ..ffmpeg::read_probe(&name, &answer).unwrap() }
}

/// How bright each picture of a video is, and how loud it is while it is seen.
async fn seen_and_heard(folder: &Path, video: &Path, fps: usize) -> Vec<(u8, i32)> {
    let video = video.to_string_lossy();
    ffmpeg(
        folder,
        args(&format!("-y -v error -i {video} -vf crop=iw/4:ih/4,scale=1:1,format=gray -f rawvideo seen.raw")),
    )
    .await;
    ffmpeg(folder, args(&format!("-y -v error -i {video} -ac 1 -ar 48000 -f s16le heard.raw"))).await;
    let seen = std::fs::read(folder.join("seen.raw")).unwrap();
    let heard = std::fs::read(folder.join("heard.raw")).unwrap();
    let heard: Vec<i32> = heard.as_chunks().0.iter().map(|b| i32::from(i16::from_le_bytes(*b))).collect();
    let loud = |n: usize| heard.iter().skip(n * 48_000 / fps).take(48_000 / fps).map(|v| v.abs()).max().unwrap_or(0);
    seen.iter().enumerate().map(|(n, b)| (*b, loud(n))).collect()
}

/// One scene and no sound, three pictures, an odd size, a sound that begins late: each of them gets its small copy and its stills.
#[tokio::test]
#[ignore = "needs a real FFmpeg"]
async fn all_kinds_of_videos_are_got_ready() {
    for (name, how) in [
        ("still.mp4", "-f lavfi -i testsrc=s=1080x1920:r=30:d=6 -pix_fmt yuv420p"),
        ("short.mp4", "-f lavfi -i testsrc=s=640x360:r=30:d=0.1 -pix_fmt yuv420p"),
        ("odd.mkv", "-f lavfi -i testsrc=s=641x359:r=25:d=3 -pix_fmt yuv444p"),
        ("fast.mp4", "-f lavfi -i testsrc=s=640x360:r=120:d=2 -pix_fmt yuv420p"),
        ("late.mp4", "-f lavfi -i testsrc=s=640x360:r=30:d=3 -itsoffset 1.5 -f lavfi -i sine=d=1.5 -pix_fmt yuv420p"),
    ] {
        let folder = local::sample::folder();
        ffmpeg(&folder, args(&format!("-y -v error {how} -c:v libx264 -preset ultrafast {name}"))).await;
        let file = look_at(&folder, &folder.join(name), "a").await;
        ffmpeg(&folder, ffmpeg::prepare(&folder.join(name), &file)).await;
        let small = look_at(&folder, &folder.join(ffmpeg::small_copy(Kind::Video)), "a").await;
        assert!(
            (small.long - file.long).abs() <= 80 && small.width.max(small.height) >= 540,
            "{name}: {small:?} of {file:?}"
        );
        let scenes = ffmpeg::read_scenes(&std::fs::read_to_string(folder.join(ffmpeg::SCENES)).unwrap(), file.long);
        assert_eq!((scenes.len(), scenes[0].from, scenes[0].to), (1, 0, file.long), "{name}");
        assert!(std::fs::metadata(folder.join(ffmpeg::STRIP)).unwrap().len() > 500, "{name}");
        println!("{name}: {} ms, {}x{}", file.long, small.width, small.height);
    }
}

/// A text file that names other files, with the name of a video.
#[tokio::test]
#[ignore = "needs a real FFmpeg"]
async fn a_list_of_files_is_no_video() {
    let folder = local::sample::folder();
    ffmpeg(&folder, args("-y -v error -f lavfi -i testsrc=s=640x360:d=1 -c:v libx264 private.mp4")).await;
    for (name, text) in [
        ("concat.mp4", "ffconcat version 1.0\nfile private.mp4\n"),
        ("list.mp4", "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1.0,\nprivate.mp4\n#EXT-X-ENDLIST\n"),
        ("list.m3u8", "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1.0,\nprivate.mp4\n#EXT-X-ENDLIST\n"),
    ] {
        std::fs::write(folder.join(name), text).unwrap();
        let e = run::ask(&program("ffprobe"), ffmpeg::probe(&folder.join(name)), &folder).await.unwrap_err();
        assert!(e.message.contains("not a video, picture or sound that can be read"), "{name}: {}", e.message);
    }
}

/// A flash and a tone at the same moment, every second. However it is cut, both stay together, and not one picture is lost.
#[tokio::test]
#[ignore = "needs a real FFmpeg"]
async fn cuts_are_exact() {
    let folder = local::sample::folder();
    ffmpeg(
        &folder,
        args("-y -v error -f lavfi -i color=black:s=1280x720:r=30000/1001:d=20,drawbox=c=white:t=fill:enable='lt(mod(t\\,1)\\,0.1)' -f lavfi -i aevalsrc=if(lt(mod(t\\,1)\\,0.1)\\,0.5*sin(2*PI*1000*t)\\,0):s=44100:d=20 -c:v libx264 -preset ultrafast -g 250 -c:a aac -b:a 128k flash.mp4"),
    )
    .await;
    ffmpeg(&folder, args("-y -v error -f lavfi -i testsrc2=s=1080x1920:d=1 -frames:v 1 picture.png")).await;
    ffmpeg(&folder, args("-y -v error -f lavfi -i sine=f=300:d=30 song.mp3")).await;
    let paths = ["flash.mp4", "picture.png", "song.mp3"].map(|n| folder.join(n));
    let mut files: Vec<File> = Vec::new();
    for (path, letter) in paths.iter().zip(["a", "b", "c"]) {
        files.push(look_at(&folder, path, letter).await);
    }
    assert_eq!([files[0].kind, files[1].kind, files[2].kind], [Kind::Video, Kind::Picture, Kind::Sound]);

    // Getting it ready.
    let begun = Instant::now();
    ffmpeg(&folder, ffmpeg::prepare(&paths[0], &files[0])).await;
    println!("ready in {:?}", begun.elapsed());
    let heard = loud::listen(std::fs::File::open(folder.join(ffmpeg::SOUND)).unwrap()).unwrap();
    assert_eq!(heard.quiet.len(), 20, "{:?}", heard.quiet);
    assert!(
        heard.quiet.iter().enumerate().all(|(n, q)| (q.0 - n as Ms * 1_000 - 100).abs() <= 30),
        "{:?}",
        heard.quiet
    );
    files[0].quiet = heard.quiet;
    files[0].scenes =
        ffmpeg::read_scenes(&std::fs::read_to_string(folder.join(ffmpeg::SCENES)).unwrap(), files[0].long);
    let small = look_at(&folder, &folder.join("preview.mp4"), "x").await;
    assert_eq!((small.width, small.height), (960, 540));
    assert!((small.long - files[0].long).abs() < 50, "{} {}", small.long, files[0].long);
    ffmpeg(&folder, ffmpeg::sheet(&files[0].scenes)).await;
    ffmpeg(&folder, ffmpeg::prepare(&paths[1], &files[1])).await;
    ffmpeg(&folder, ffmpeg::prepare(&paths[2], &files[2])).await;

    // Many odd cuts, a picture, a title, subtitles and music.
    let wishes = json!([
        { "do": "add", "file": "a", "from": 0.4, "to": 3.271 }, { "do": "add", "file": "a", "from": 7.913, "to": 8.45 },
        { "do": "add", "file": "a", "from": 11.0, "to": 13.333 }, { "do": "add", "file": "b", "to": 1.5 }, { "do": "add", "file": "a", "from": 15.95, "to": 19.99 },
        { "do": "title", "text": "Hello {there}", "from": 0, "to": 2, "place": "top" }
    ]);
    let film = |list: serde_json::Value, cut: &Cut| {
        apply(cut, &files, &serde_json::from_value::<Vec<Wish>>(list).unwrap()).unwrap().0
    };
    let cut = film(wishes, &Cut::default());
    for (fps, lines) in [(30, 1_080), (25, 720)] {
        let cut = Cut { fps, ..cut.clone() };
        let quality = Quality { lines, preset: "veryfast".into(), ..Default::default() };
        let render = Render { cut: &cut, files: &files, paths: &paths, quality: &quality };
        std::fs::write(folder.join(ffmpeg::TITLES), render.titles()).unwrap();
        std::fs::write(folder.join(ffmpeg::PARTS), render.parts()).unwrap();
        let begun = Instant::now();
        for n in 0..cut.clips.len() {
            ffmpeg(&folder, render.clip(n).unwrap()).await;
        }
        let out = folder.join(format!("out-{fps}.mp4"));
        ffmpeg(&folder, render.finish("Try", &out).unwrap()).await;
        println!("{} ms made in {:?}", cut.long(), begun.elapsed());
        let made = look_at(&folder, &out, "x").await;
        assert_eq!((made.width, made.height, made.fps), (lines * 16 / 9, lines, f64::from(fps)));
        let all = seen_and_heard(&folder, &out, fps as usize).await;
        let pictures: u64 = render.pictures().iter().map(|p| p.1).sum();
        assert_eq!(all.len() as u64, pictures, "not one picture more or less");
        // Where a flash begins a tone begins, give or take one picture.
        let begins = |on: &dyn Fn(&(u8, i32)) -> bool| -> Vec<usize> {
            (1..all.len()).filter(|n| on(&all[*n]) && !on(&all[n - 1])).collect()
        };
        let still = render.pictures()[3];
        let moving = |n: &usize| !(still.0 as usize..=(still.0 + still.1) as usize).contains(n);
        let flashes: Vec<usize> = begins(&|p| p.0 > 128).into_iter().filter(moving).collect();
        let tones: Vec<usize> = begins(&|p| p.1 > 6_000).into_iter().filter(moving).collect();
        println!("flashes {flashes:?}\ntones   {tones:?}");
        assert!(flashes.len() >= 9 && flashes.len() == tones.len());
        assert!(flashes.iter().zip(&tones).all(|(f, t)| f.abs_diff(*t) <= 1));
    }

    // Tall, with blurred sides, and with music.
    let tall = film(
        json!([{ "do": "shape", "shape": "tall" }, { "do": "frame", "id": "c1", "whole": true }, { "do": "sound", "file": "c", "percent": 40, "fade": 1 }]),
        &cut,
    );
    let quality = Quality { preset: "veryfast".into(), ..Default::default() };
    let render = Render { cut: &tall, files: &files, paths: &paths, quality: &quality };
    std::fs::write(folder.join(ffmpeg::TITLES), render.titles()).unwrap();
    std::fs::write(folder.join(ffmpeg::PARTS), render.parts()).unwrap();
    for n in 0..tall.clips.len() {
        ffmpeg(&folder, render.clip(n).unwrap()).await;
    }
    let out = folder.join("tall.mp4");
    ffmpeg(&folder, render.finish("Tall", &out).unwrap()).await;
    let made = look_at(&folder, &out, "x").await;
    assert_eq!((made.width, made.height), (1_080, 1_920));
    println!("look at {}", folder.display());
}
