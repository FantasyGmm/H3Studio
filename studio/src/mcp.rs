//! MCP stdio adapter. A separate process speaks JSON-RPC, while only the GUI
//! owns and mutates the queue. No shell commands, settings changes or deletes.
pub mod ipc;
use crate::{
    engine::{Res, Spec},
    export::Export,
    queue::Studio,
};
pub use ipc::Control;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read, Write},
    path::Path,
};

const MAX: u64 = 256 * 1024;
fn schema(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{
        "type":"object","properties":properties,"additionalProperties":false,"required":required}})
}
fn tools() -> Vec<Value> {
    let id = json!({"id":{"type":"integer","minimum":1}});
    let mut output = json!({
        "encoder":{"type":"string","enum":["cpu","auto","nvenc","amf","qsv"]},
        "codec":{"type":"string","enum":["h264","hevc","av1","vp9","mpeg4","prores"]},
        "format":{"type":"string","enum":["mp4","mov","mkv","webm","ts","avi"]},
        "fps":{"type":"integer","minimum":1,"maximum":120,"description":"Output FPS, default 24"},
        "motion":{"type":"string","enum":["off","auto","cpu","nvidia","amd","qsv","vpl","vfx"]},
        "scaler":{"type":"string","enum":["auto","cpu","cuda","vulkan","amd","rtx","rtxdriver","vfx","qsv","vpl"]},
        "decoder":{"type":"string","enum":["cpu","auto","nvdec","amf","qsv"]},
        "device":{"type":"string","maxLength":160},
        "hdr":{"type":"string","enum":["off","auto","cpu","vfx","vulkan","sdr"]},
        "strict_hdr":{"type":"boolean"},
        "peak":{"type":"integer","minimum":400,"maximum":2000},
        "vsr_quality":{"type":"integer","minimum":16,"maximum":19},
        "strength":{"type":"integer","minimum":0,"maximum":100},
        "vqe":{"type":"integer","minimum":2,"maximum":40},
        "fps_milli":{"type":"integer","minimum":1000,"maximum":120000,"description":"Milliframes per second, e.g. 59940. Overrides fps."},
        "percent":{"type":"integer","enum":[150,200,300,400],"description":"Upscale percent. Requires scaler."},
        "quality":{"type":"integer","minimum":0,"maximum":63},
        "bitrate":{"type":"integer","minimum":0,"maximum":500000,"description":"kbps, 0 for quality mode"},
        "depth":{"type":"integer","enum":[8,10]},
        "fallback":{"type":"boolean","description":"Retry failed hardware stages on CPU, default true"}
    });
    let mut generate = json!({
        "prompt":{"type":"string","minLength":1,"maxLength":8000},
        "mode":{"type":"string","enum":["t2va","fl2va","ref2va"]},
        "assets":{"type":"array","maxItems":24,"items":{"type":"object","required":["kind","path"],"additionalProperties":false,
            "properties":{"kind":{"type":"string","enum":["image","last","video","audio","lora"]},"path":{"type":"string","description":"Absolute local file"},"scale":{"type":"number"}}}},
        "width":{"type":"integer","multipleOf":32,"minimum":32,"maximum":4096},
        "height":{"type":"integer","multipleOf":32,"minimum":32,"maximum":4096},
        "frames":{"type":"integer","minimum":22,"maximum":345,"description":"Frames per segment at 24 fps, 17n+5 (22 to 345)."},
        "steps":{"type":"integer","minimum":0,"maximum":1000},
        "seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
        "gpu":{"type":"integer","minimum":-1},
        "ram":{"type":"integer","minimum":0,"description":"MiB, 0 for auto"},
        "vram":{"type":"integer","minimum":0,"description":"MiB, 0 for auto"},
        "keep":{"type":"boolean","description":"Keep lossless master"}
    });
    generate
        .as_object_mut()
        .unwrap()
        .extend(output.as_object().unwrap().clone());
    output["id"] = id["id"].clone();
    vec![
        schema(
            "h3_status",
            "Inspect the running Studio queue, engine and FFmpeg capabilities.",
            json!({}),
            &[],
        ),
        schema(
            "h3_jobs",
            "Read recent jobs or one ID, including progress and finished media paths.",
            json!({"id":id["id"],"limit":{"type":"integer","minimum":1,"maximum":50}}),
            &[],
        ),
        schema(
            "h3_generate",
            "Queue a video. Defaults to 832x480, 124 frames, MP4 H.264. Returns a job ID.",
            generate,
            &["prompt"],
        ),
        schema(
            "h3_reexport",
            "Queue a new export of an existing job without rerunning the model.",
            output,
            &["id"],
        ),
        schema(
            "h3_cancel",
            "Cancel one queued or running job.",
            id.clone(),
            &["id"],
        ),
        schema(
            "h3_retry",
            "Requeue a job with the same parameters.",
            id,
            &["id"],
        ),
        schema(
            "h3_pause",
            "Pause dispatch after the active job finishes.",
            json!({}),
            &[],
        ),
        schema("h3_resume", "Resume queue dispatch.", json!({}), &[]),
    ]
}
fn validate(args: &Value, s: &Value) -> Res<()> {
    if let Some(values) = s["enum"].as_array() {
        if !values.contains(args) {
            return Err("不支持的选项".into());
        }
    }
    match s["type"].as_str() {
        Some("object") => {
            let fields = args.as_object().ok_or("参数必须是对象")?;
            for key in s["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !fields.contains_key(key) {
                    return Err(format!("缺少参数 {key}"));
                }
            }
            for (key, value) in fields {
                let sub = s["properties"]
                    .get(key)
                    .ok_or_else(|| format!("未知参数 {key}"))?;
                validate(value, sub).map_err(|e| format!("{key} · {e}"))?;
            }
        }
        Some("array") => {
            let items = args.as_array().ok_or("需要数组")?;
            if items.len() as u64 > s["maxItems"].as_u64().unwrap_or(u64::MAX) {
                return Err("素材过多".into());
            }
            for v in items {
                validate(v, &s["items"])?;
            }
        }
        Some("integer") => {
            let n = args.as_i64().ok_or("需要整数")?;
            if n < s["minimum"].as_i64().unwrap_or(i64::MIN)
                || n > s["maximum"].as_i64().unwrap_or(i64::MAX)
                || n % s["multipleOf"].as_i64().unwrap_or(1) != 0
            {
                return Err("超出可用范围".into());
            }
        }
        Some("boolean") if args.is_boolean() => (),
        Some("number") if args.is_number() => (),
        Some("string") if args.is_string() => {
            let n = args.as_str().unwrap().chars().count() as u64;
            if n < s["minLength"].as_u64().unwrap_or(0)
                || n > s["maxLength"].as_u64().unwrap_or(32768)
            {
                return Err("文本长度有误".into());
            }
        }
        _ => return Err("参数类型不匹配".into()),
    }
    Ok(())
}
fn export_args(a: &Value) -> Res<(String, Export)> {
    let format = a["format"].as_str().unwrap_or("mp4");
    if a.get("percent").is_some() && a.get("scaler").is_none() {
        return Err("请指定 scaler".into());
    }
    let mut o = json!({"codec":"h264","fps":a["fps"].as_u64().unwrap_or(24)*1000,
        "quality":18,"bitrate":0,"speed":2,"gop":0,"depth":8,"audio":192,"profile":2,"keep":false,"fallback":true});
    if let Some(rate) = a.get("fps_milli") {
        o["fps"] = rate.clone();
    }
    for key in [
        "decoder",
        "device",
        "hdr",
        "strict_hdr",
        "peak",
        "vsr_quality",
        "strength",
        "vqe",
        "encoder",
        "codec",
        "quality",
        "bitrate",
        "depth",
        "keep",
        "motion",
        "fallback",
    ] {
        if let Some(v) = a.get(key) {
            o[key] = v.clone()
        }
    }
    if let Some(method) = a.get("scaler") {
        o["resize"] = json!({"method":method,"percent":a["percent"].as_u64().unwrap_or(200)});
    }
    let options: Export = serde_json::from_value(o).map_err(|e| e.to_string())?;
    options.validate(format)?;
    Ok((format.into(), options))
}
fn spec(a: &Value) -> Res<Spec> {
    let (format, export) = export_args(a)?;
    let mut s = json!({"prompt":a["prompt"],"mode":"t2va","width":832,"height":480,"frames":124,"steps":0,
        "seed":getrandom::u32().map_err(|e|e.to_string())?,"format":format,"export":export,
        "gpu":-1,"ram":0,"vram":0,"rough":0,"kv":6144,"image_edge":2048,"video_edge":768,"live":true,"assets":[]});
    for key in [
        "mode", "width", "height", "frames", "steps", "seed", "gpu", "ram", "vram", "assets",
    ] {
        if let Some(v) = a.get(key) {
            s[key] = v.clone()
        }
    }
    for asset in s["assets"].as_array_mut().unwrap() {
        if asset.get("scale").is_none() {
            asset["scale"] = json!(1.0)
        }
    }
    let mut request: Spec = serde_json::from_value(s).map_err(|e| e.to_string())?;
    request.validate()?;
    for asset in &mut request.assets {
        if asset.kind == "video" {
            asset.embedded = crate::engine::embedded_audio(&asset.path)
        }
    }
    Ok(request)
}
pub(super) fn dispatch(st: &Studio, call: Value) -> Res<Value> {
    let name = call["name"].as_str().ok_or("缺少工具名称")?;
    let tool = tools()
        .into_iter()
        .find(|t| t["name"] == name)
        .ok_or("未知工具")?;
    let empty = json!({});
    let a = call.get("arguments").unwrap_or(&empty);
    validate(a, &tool["inputSchema"])?;
    let id = a["id"].as_u64().unwrap_or_default();
    match name {
        "h3_status" => {
            let paths = st.lock().paths.clone();
            let caps = paths.capabilities(&st.data.join("cache"));
            let media = crate::export::probe::catalog(&st.root, &st.data, false)?;
            let mut scalers = Vec::new();
            if media.cpu {
                scalers.push(crate::export::Scaler::Cpu);
            }
            for d in &media.devices {
                for m in &d.scalers {
                    if !scalers.contains(m) {
                        scalers.push(*m);
                    }
                }
            }
            let state = st.lock();
            Ok(
                json!({"paused":state.paused,"active":state.jobs.iter().filter(|j|j.active()).count(),
                "ready":paths.check().is_ok()&&caps.detected,"engine":caps,"ffmpeg_scalers":scalers,"media":media,"drivers":crate::accelerators()}),
            )
        }
        "h3_jobs" => {
            let state = st.lock();
            let jobs:Vec<_>=state.jobs.iter().filter(|j|id==0||id==j.id).take(a["limit"].as_u64().unwrap_or(10) as usize).map(|j|json!({
                "id":j.id,"status":j.status,"progress":j.progress,"encoding_percent":j.encoded,
                "frames":j.spec.total_frames(),"seed":j.spec.seed,"preview":j.preview,"error":j.error,
                "actual_export":j.actual_export,"fallback":if j.fallback_reasons.is_empty(){None}else{j.actual_export.as_ref()},"fallback_reasons":j.fallback_reasons,"output":(j.status=="done").then_some(&j.output),"master":j.master
            })).collect();
            Ok(json!({"paused":state.paused,"jobs":jobs}))
        }
        "h3_generate" => Ok(json!({"id":st.enqueue(spec(a)?)?})),
        "h3_reexport" => {
            let (format, o) = export_args(a)?;
            Ok(json!({"id":st.reexport(id,format,o)?}))
        }
        "h3_retry" => Ok(json!({"id":st.retry(id)?})),
        "h3_pause" | "h3_resume" | "h3_cancel" => {
            st.action(&name[3..], id)?;
            Ok(json!({"ok":true}))
        }
        _ => Err("未知工具".into()),
    }
}
fn rpc(request: Value, call: impl FnOnce(Value) -> Res<Value>) -> Option<Value> {
    let id = &request["id"];
    let error = |code: i32, message: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
    if request["jsonrpc"] != "2.0"
        || !request["method"].is_string()
        || !(id.is_string() || id.is_number() || id.is_null())
    {
        return Some(error(-32600, "Invalid Request"));
    }
    request.get("id")?;
    let params = &request["params"];
    let result = match request["method"].as_str()? {
        "initialize" => {
            let versions = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
            let v = params["protocolVersion"]
                .as_str()
                .filter(|v| versions.contains(v))
                .unwrap_or(versions[0]);
            json!({"protocolVersion":v,"serverInfo":{"name":"h3-studio","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{}}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            if !tools().iter().any(|t| t["name"] == params["name"]) {
                return Some(error(-32602, "Unknown tool"));
            }
            let (bad, text) = match call(params.clone()) {
                Ok(v) => (false, v.to_string()),
                Err(e) => (true, e),
            };
            json!({"content":[{"type":"text","text":text}],"isError":bad})
        }
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn stdio(data: &Path) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.by_ref().take(MAX + 1).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.len() as u64 > MAX {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "MCP input too large",
            ));
        }
        let response = match serde_json::from_slice(&line) {
            Ok(request) => rpc(request, |call| runtime.block_on(ipc::call(data, call))),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(response) = response {
            writeln!(out, "{response}")?;
            out.flush()?;
        }
    }
}
