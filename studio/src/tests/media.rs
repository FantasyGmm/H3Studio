use super::*;
use crate::export::{Encoder, Resize, Scaler};
use serde_json::json;

#[test]
fn scaler_list_requires_filters_and_matching_drivers() {
    let list="... scale V->V\n... hwupload_cuda V->V\n... hwdownload V->V\n... scale_cuda V->V\n... sr_amf V->V\n... libplacebo V->V\n";
    let nvidia = crate::Accelerators {
        nvdec: true,
        vulkan: true,
        ..Default::default()
    };
    assert_eq!(
        export::supported_scalers(list, &nvidia),
        vec![Scaler::Cpu, Scaler::Cuda, Scaler::Vulkan]
    );
    assert_eq!(
        export::supported_scalers(
            list,
            &crate::Accelerators {
                amd: true,
                ..Default::default()
            }
        ),
        vec![Scaler::Cpu, Scaler::Amd]
    );
    assert_eq!(
        export::supported_scalers(list, &Default::default()),
        vec![Scaler::Cpu]
    );
    assert!(export::supported_scalers("... scale_cuda V->V", &nvidia).is_empty());
    assert!(
        export::supported_scalers(&format!("{list}... vsr_drv_cuda V->V"), &nvidia)
            .contains(&Scaler::RtxDriver)
    );
}

#[test]
fn retired_window_preserves_history_without_allowing_new_renders() {
    let mut saved = serde_json::to_value(spec()).unwrap();
    saved["extensions"]["window"] =
        json!({"frames":39,"overlap":22,"blend":"dpb","checkpoint":true});
    let mut old: Spec = serde_json::from_value(saved).unwrap();
    assert!(old.validate().is_err());
    old.extensions.window = None;
    old.frames = 719;
    assert!(old.validate().is_err());
    assert_eq!(options("h264", 24000).frame_count(&old), 719);
}
#[test]
fn decode_progress_tracks_native_vae_steps() {
    let mut p = Progress::default();
    p.read("DiT 1/29 17.00 s");
    p.read("DiT total 430.00 s");
    p.read("video VAE 3/20");
    assert_eq!(
        (p.stage.as_str(), p.step, p.total, p.seconds),
        ("音视频解码", 3, 20, 0.)
    );
}
#[test]
fn resize_after_motion_and_fallback_preserve_nvenc() {
    let mut s = spec();
    s.format = "mp4".into();
    let mut o = options("h264", 48000);
    o.encoder = Encoder::Nvenc;
    o.motion = export::Motion::Nvidia;
    o.fallback = true;
    for (method, needle) in [
        (Scaler::Rtx, "vsr_cuda="),
        (Scaler::RtxDriver, "vsr_drv_cuda="),
        (Scaler::Cuda, "scale_cuda="),
        (Scaler::Amd, "sr_amf="),
        (Scaler::Vulkan, "libplacebo="),
        (Scaler::Cpu, "scale=w="),
    ] {
        o.resize = Some(Resize {
            method,
            percent: 300,
        });
        assert_eq!(o.output_size([384, 224]).unwrap(), [1152, 672]);
        assert!(o.output_size([4096, 4096]).is_err());
        let cmd = o
            .command(
                &s,
                Path::new("ffmpeg"),
                Path::new("in"),
                Path::new("out"),
                Path::new("."),
                [384, 224],
            )
            .unwrap();
        let vf = cmd
            .get_args()
            .map(|v| v.to_string_lossy())
            .find(|v| v.contains("trim=end_frame"))
            .unwrap();
        assert!(vf.find("trim=end_frame=248").unwrap() < vf.find(needle).unwrap());
        if method != Scaler::Cpu {
            assert!(!o.retry_software("No space left on device"));
            assert!(o.retry_software(&format!("Error initializing {needle}")));
            assert_eq!(o.resize.unwrap().method, Scaler::Cpu);
            assert!(o.nvenc() && o.gpu_motion());
        }
    }
    o.resize.as_mut().unwrap().percent = 250;
    assert!(o.output_size([384, 224]).is_err());
}

#[test]
fn mcp_commands_are_bounded_and_skip_prompt_history() {
    let (st, root) = fixture("mcp");
    let invoke =
        |name: &str, a: serde_json::Value| mcp::dispatch(&st, json!({"name":name,"arguments":a}));
    assert!(invoke("h3_remove", json!({"id":1})).is_err());
    assert!(invoke("h3_generate", json!({"prompt":"test","output":"x"})).is_err());
    assert!(invoke("h3_jobs", json!({"limit":51})).is_err());
    assert!(invoke("h3_generate", json!({"prompt":"test","frames":1450})).is_err());
    invoke("h3_pause", json!({})).unwrap();
    let id = st.enqueue(spec()).unwrap();
    let j = invoke("h3_jobs", json!({"id":id})).unwrap();
    assert_eq!(j["paused"], true);
    assert_eq!(j["jobs"][0]["id"], id);
    assert!(j["jobs"][0].get("prompt").is_none());
    invoke("h3_cancel", json!({"id":id})).unwrap();
    assert_eq!(st.lock().jobs[0].status, "cancelled");
    fs::remove_dir_all(root).unwrap();
}
