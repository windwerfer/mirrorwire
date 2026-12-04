//! Rate-control helpers: which mode a backend really uses, how it is applied to the codec
//! context or the VAAPI option dictionary, and the one-line summary shown in the status.

use super::{EncoderBackend, EncoderConfig, RateControl};
use anyhow::Result;
use ffmpeg_next::{encoder, ffi, Dictionary};

pub(super) fn effective_rc(backend: EncoderBackend, rc: RateControl) -> RateControl {
    match (backend, rc) {
        (_, RateControl::Auto) => RateControl::Cbr,
        (EncoderBackend::X264, RateControl::Icq) => RateControl::Cqp,
        (EncoderBackend::VideoToolbox, RateControl::Icq) => RateControl::Cqp,
        // The Windows backends have no ICQ mode we rely on: constant QP is the closest.
        (
            EncoderBackend::Nvenc
            | EncoderBackend::Amf
            | EncoderBackend::Qsv
            | EncoderBackend::MediaFoundation
            | EncoderBackend::OpenH264,
            RateControl::Icq,
        ) => RateControl::Cqp,
        (_, other) => other,
    }
}

pub(super) fn apply_rate_control(
    enc: &mut encoder::video::Video,
    backend: EncoderBackend,
    rc: RateControl,
    bitrate: i64,
    qp: u32,
) -> Result<()> {
    let bitrate = bitrate.max(100_000);
    let maxrate = match rc {
        RateControl::Vbr => bitrate + bitrate / 4,
        _ => bitrate,
    };
    // VBV of 100 ms of bitrate: a scene change or IDR can't produce a frame
    // that takes several hundred ms to send (the old 2 s buffer let one
    // frame grow to megabytes, which stalled Wi-Fi and the viewer).
    let buffer = (bitrate / 10).clamp(1, i32::MAX as i64) as i32;
    match rc {
        RateControl::Cqp | RateControl::Icq => {
            enc.set_bit_rate(0);
            enc.set_max_bit_rate(0);
            // SAFETY: `raw` points to the live `AVCodecContext` owned by `enc` (borrowed
            // mutably); only plain integer fields are set.
            unsafe {
                let raw = enc.as_mut_ptr();
                (*raw).qmin = qp as i32;
                (*raw).qmax = qp as i32;
                (*raw).rc_buffer_size = 0;
            }
        }
        _ => {
            enc.set_bit_rate(bitrate as usize);
            enc.set_max_bit_rate(maxrate as usize);
            // SAFETY: as above, plain integer fields of the live codec context.
            unsafe {
                let raw = enc.as_mut_ptr();
                (*raw).rc_buffer_size = buffer;
                (*raw).rc_initial_buffer_occupancy = buffer / 10 * 9;
            }
        }
    }
    let _ = backend;
    Ok(())
}

/// Low-latency options of the Windows FFmpeg backends (D28). Names and values come from FFmpeg's
/// official codec documentation (https://ffmpeg.org/ffmpeg-codecs.html, read 2026-12-04) unless
/// marked UNVERIFIED (not in the pages read: they are passed anyway and an encoder that does not
/// know one fails to open, which falls through to the next backend in the Auto order, and the
/// reason is shown in the window).
///
/// B-frames are off for every backend through `max_b_frames = 0` on the codec context
/// (`open_with`); `AV_CODEC_FLAG_LOW_DELAY` is set there too. IDR on demand is the keyframe
/// request of the pipeline (`picture::Type::I`); whether each encoder turns that into an IDR is
/// only proven by the stream test on hardware (docs/agents/windows-presenter-plan.md 4.2).
pub(super) fn apply_windows_opts(
    opts: &mut Dictionary,
    backend: EncoderBackend,
    rc: RateControl,
    config: &EncoderConfig,
) {
    let constant_qp = matches!(rc, RateControl::Cqp);
    match backend {
        EncoderBackend::Nvenc => {
            // Documented: preset p1..p7 (p1 fastest), tune ull (ultra low latency), zerolatency
            // ("no reordering delay"), forced-idr ("when forcing keyframes, force IDR frames"),
            // rc constqp|vbr|cbr, rc-lookahead (0 = off), delay (frames of output delay).
            opts.set("preset", "p1");
            opts.set("tune", "ull");
            opts.set("zerolatency", "1");
            opts.set("forced-idr", "1");
            opts.set("rc-lookahead", "0");
            opts.set("delay", "0");
            opts.set("profile", "high");
            match rc {
                RateControl::Cqp => {
                    opts.set("rc", "constqp");
                    opts.set("qp", &config.qp.to_string());
                }
                RateControl::Vbr => opts.set("rc", "vbr"),
                _ => opts.set("rc", "cbr"),
            }
        }
        EncoderBackend::Amf => {
            // UNVERIFIED (the AMF section was not in the pages read): `usage` with the value
            // `ultralowlatency`, `rc` (cqp|cbr|vbr_latency), `forced_idr`, `profile`.
            opts.set("usage", "ultralowlatency");
            opts.set("forced_idr", "1");
            opts.set("profile", "high");
            if constant_qp {
                opts.set("rc", "cqp");
                let qp = config.qp.to_string();
                opts.set("qp_i", &qp);
                opts.set("qp_p", &qp);
            } else if rc == RateControl::Vbr {
                opts.set("rc", "vbr_latency");
            } else {
                opts.set("rc", "cbr");
            }
        }
        EncoderBackend::Qsv => {
            // Documented: async_depth, forced_idr ("forcing I frames as IDR frames"), preset
            // veryfast..veryslow. UNVERIFIED here: `look_ahead` (only named in the rate-control
            // text of the page), `profile`.
            opts.set("async_depth", "1");
            opts.set("forced_idr", "1");
            opts.set("preset", "veryfast");
            opts.set("look_ahead", "0");
            opts.set("profile", "high");
        }
        EncoderBackend::MediaFoundation => {
            // Documented: rate_control (default|cbr|pc_vbr|u_vbr|quality|ld_vbr|g_vbr|gld_vbr),
            // scenario (default|display_remoting|video_conference|...), quality 0-100 (-1 =
            // default), hw_encoding (force hardware, default off, so Microsoft's own software
            // encoder stays the last resort inside this backend). UNVERIFIED: that the keyframe
            // request becomes an IDR, and the effect of `scenario` on latency.
            opts.set("scenario", "display_remoting");
            opts.set(
                "rate_control",
                if rc == RateControl::Vbr {
                    "pc_vbr"
                } else {
                    "cbr"
                },
            );
            if constant_qp {
                // quality is 0-100, higher is better: QP 10..40 maps to about 100..0.
                let q = 100u32.saturating_sub(config.qp.saturating_sub(10).min(30) * 100 / 30);
                opts.set("rate_control", "quality");
                opts.set("quality", &q.to_string());
            }
        }
        EncoderBackend::OpenH264 => {
            // Documented: profile ("main" enables CABAC), allow_skip_frames ("skipping frames
            // to hit the target bitrate", off here so every frame in gives a packet out).
            // UNVERIFIED: `rc_mode` values (bitrate) and that qp is honoured.
            opts.set("profile", "main");
            opts.set("allow_skip_frames", "0");
            opts.set("rc_mode", "bitrate");
        }
        _ => {}
    }
}

pub(super) fn apply_vaapi_opts(
    opts: &mut Dictionary,
    rc: RateControl,
    bitrate: i64,
    config: &EncoderConfig,
    low_power: bool,
) {
    let mode = match rc {
        RateControl::Cbr => "CBR",
        RateControl::Vbr => "VBR",
        RateControl::Cqp => "CQP",
        RateControl::Icq => "ICQ",
        RateControl::Auto => "CBR",
    };
    opts.set("rc_mode", mode);
    opts.set("async_depth", "1");
    opts.set("profile", "high");
    opts.set("low_power", if low_power { "1" } else { "0" });
    if config.intra_refresh {
        opts.set("idr_interval", "0");
        opts.set("int_ref_type", "1");
    }
    match rc {
        RateControl::Cqp => {
            opts.set("qp", &config.qp.to_string());
        }
        RateControl::Icq => {
            opts.set("quality", &config.qp.to_string());
        }
        RateControl::Vbr => {
            opts.set("maxrate", &bitrate.to_string());
            opts.set("b", &bitrate.to_string());
        }
        _ => {
            opts.set("b", &bitrate.to_string());
            opts.set("maxrate", &bitrate.to_string());
        }
    }
}

pub(super) fn describe_rc(
    enc: &encoder::Video,
    name: &str,
    rc: RateControl,
    config: &EncoderConfig,
    conversion: &str,
) -> String {
    // SAFETY: `raw` points to the live codec context owned by `enc`; we only read integer fields.
    let (bit_rate, max_rate, buf, gop, profile, qmin, qmax) = unsafe {
        let raw = enc.as_ptr();
        (
            (*raw).bit_rate,
            (*raw).rc_max_rate,
            (*raw).rc_buffer_size,
            (*raw).gop_size,
            (*raw).profile,
            (*raw).qmin,
            (*raw).qmax,
        )
    };
    let profile = match profile {
        x if x == ffi::FF_PROFILE_H264_HIGH => "high".to_owned(),
        x if x == ffi::FF_PROFILE_H264_MAIN => "main".to_owned(),
        x if x == ffi::FF_PROFILE_H264_BASELINE => "baseline".to_owned(),
        x => format!("{x}"),
    };
    format!(
        "encoder {name} {}x{}  rc={} ({})  bitrate={:.2}/{:.2} Mbit/s  vbv={:.2} Mbit  qp={}/qmin={qmin}/qmax={qmax}  profile={profile}  gop={gop}  bframes=0  convert={conversion}",
        config.width,
        config.height,
        rc.as_str(),
        if matches!(rc, RateControl::Cqp | RateControl::Icq) {
            "quality"
        } else {
            "bitrate"
        },
        bit_rate as f64 / 1e6,
        max_rate as f64 / 1e6,
        buf as f64 / 1e6,
        config.qp,
    )
}
