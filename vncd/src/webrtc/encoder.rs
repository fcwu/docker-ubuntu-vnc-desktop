//! ffmpeg command lines for the WebRTC encoders.

use wayland_client::protocol::wl_shm::Format;

/// ffmpeg's name for a wl_shm format, for the formats screencopy offers on
/// the pixman renderer. All of them are 4 bytes a pixel.
pub fn pix_fmt(format: Format) -> Option<&'static str> {
    Some(match format {
        Format::Xrgb8888 => "bgr0",
        Format::Argb8888 => "bgra",
        Format::Xbgr8888 => "rgb0",
        Format::Abgr8888 => "rgba",
        _ => return None,
    })
}

/// Raw frames of `width`x`height` in `pix_fmt` on stdin, H.264 Annex B
/// with an access unit delimiter in front of every picture on stdout.
pub fn video_args(width: u32, height: u32, pix_fmt: &str) -> Vec<String> {
    let size = format!("{width}x{height}");
    [
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        pix_fmt,
        "-video_size",
        &size,
        "-framerate",
        "30",
        "-i",
        "-",
        "-vf",
        "crop=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-tune",
        "zerolatency",
        "-profile:v",
        "baseline",
        "-g",
        "60",
        "-x264-params",
        "aud=1:repeat-headers=1",
        "-flush_packets",
        "1",
        "-f",
        "h264",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The monitor of the `vncd` sink as 20 ms Opus packets in Ogg on stdout.
pub fn audio_args() -> Vec<String> {
    [
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "pulse",
        "-fragment_size",
        "3840",
        "-i",
        "vncd.monitor",
        "-ac",
        "2",
        "-ar",
        "48000",
        "-c:a",
        "libopus",
        "-b:a",
        "96k",
        "-application",
        "lowdelay",
        "-frame_duration",
        "20",
        "-page_duration",
        "20000",
        "-flush_packets",
        "1",
        "-f",
        "ogg",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
        let i = args
            .iter()
            .position(|a| a == flag)
            .unwrap_or_else(|| panic!("no {flag}"));
        &args[i + 1]
    }

    #[test]
    fn formats() {
        assert_eq!(pix_fmt(Format::Xrgb8888), Some("bgr0"));
        assert_eq!(pix_fmt(Format::Argb8888), Some("bgra"));
        assert_eq!(pix_fmt(Format::Xbgr8888), Some("rgb0"));
        assert_eq!(pix_fmt(Format::Abgr8888), Some("rgba"));
        assert_eq!(pix_fmt(Format::Rgb565), None);
    }

    #[test]
    fn video() {
        let a = video_args(1600, 900, "bgr0");
        assert_eq!(after(&a, "-f"), "rawvideo");
        assert_eq!(after(&a, "-pix_fmt"), "bgr0");
        assert_eq!(after(&a, "-video_size"), "1600x900");
        assert_eq!(after(&a, "-i"), "-");
        assert_eq!(after(&a, "-c:v"), "libx264");
        assert_eq!(after(&a, "-tune"), "zerolatency");
        assert_eq!(after(&a, "-profile:v"), "baseline");
        assert!(after(&a, "-x264-params").contains("aud=1"));
        // yuv420p needs even sizes
        assert!(after(&a, "-vf").contains("crop=trunc(iw/2)*2:trunc(ih/2)*2"));
        assert_eq!(a.last().unwrap(), "-");
        assert!(a.windows(2).any(|w| w == ["-f", "h264"]));
    }

    #[test]
    fn audio() {
        let a = audio_args();
        assert_eq!(after(&a, "-f"), "pulse");
        assert_eq!(after(&a, "-i"), "vncd.monitor");
        assert_eq!(after(&a, "-c:a"), "libopus");
        assert_eq!(after(&a, "-frame_duration"), "20");
        assert_eq!(after(&a, "-ar"), "48000");
        assert!(a.windows(2).any(|w| w == ["-f", "ogg"]));
        assert_eq!(a.last().unwrap(), "-");
    }
}
