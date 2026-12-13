use std::ffi::CStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ash::vk;
use tracing::{error, info};

use crate::vulkan::GpuContext;

pub const BREADCRUMB_APPLY_EDITS: u64 = 1;
pub const BREADCRUMB_BUILD_WORK_QUEUE: u64 = 2;
pub const BREADCRUMB_FINALIZE_WORK_QUEUE: u64 = 3;
pub const BREADCRUMB_MESH_DRAW: u64 = 4;
pub const BREADCRUMB_FRAME_GRAPH_PASS: u64 = 5;

pub struct GpuCrashDump {
    pub checkpoints_available: bool,
    pub aftermath_dll_detected: bool,
}

impl GpuCrashDump {
    pub fn new(gpu: &GpuContext) -> Self {
        let checkpoints_available = gpu.diagnostic_checkpoints_loader.is_some();
        let aftermath_dll_detected = probe_aftermath_dll();
        info!(
            "BLK-24: diagnostico GPU checkpoints_nv={} aftermath_dll={}",
            checkpoints_available, aftermath_dll_detected
        );
        Self {
            checkpoints_available,
            aftermath_dll_detected,
        }
    }

    pub fn set_checkpoint(&self, gpu: &GpuContext, command_buffer: vk::CommandBuffer, marker: u64) {
        if let Some(loader) = gpu.diagnostic_checkpoints_loader.as_ref() {
            unsafe {
                loader.cmd_set_checkpoint(command_buffer, marker as *const std::ffi::c_void);
            }
        }
    }

    pub fn write_device_lost_report(
        &self,
        gpu: &GpuContext,
        telemetry_dir: &Path,
        frame_index: u64,
        camera_position: [f32; 3],
        last_pass: &str,
    ) {
        let mut checkpoints = Vec::new();
        if let Some(loader) = gpu.diagnostic_checkpoints_loader.as_ref() {
            let queue_guard = gpu.queues.graphics.queue.lock();
            unsafe {
                let count = loader.get_queue_checkpoint_data_len(*queue_guard);
                if count > 0 {
                    let mut data = vec![vk::CheckpointDataNV::default(); count];
                    loader.get_queue_checkpoint_data(*queue_guard, &mut data);
                    for entry in data {
                        let marker = entry.p_checkpoint_marker as u64;
                        checkpoints.push((format!("{:?}", entry.stage), breadcrumb_name(marker)));
                    }
                }
            }
        }

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let json = format_crash_report_json(
            timestamp,
            frame_index,
            camera_position,
            last_pass,
            self.checkpoints_available,
            self.aftermath_dll_detected,
            &checkpoints,
        );
        let _ = fs::create_dir_all(telemetry_dir);
        let path = telemetry_dir.join(format!("gpu_crash_{}.json", timestamp));
        match File::create(&path).and_then(|mut file| file.write_all(json.as_bytes())) {
            Ok(()) => error!("BLK-24: GPU crash dump salvo em {}", path.display()),
            Err(err) => error!("BLK-24: falha ao salvar GPU crash dump: {}", err),
        }
    }
}

pub fn breadcrumb_name(marker: u64) -> &'static str {
    match marker {
        BREADCRUMB_APPLY_EDITS => "ApplyEdits",
        BREADCRUMB_BUILD_WORK_QUEUE => "BuildWorkQueue",
        BREADCRUMB_FINALIZE_WORK_QUEUE => "FinalizeWorkQueue",
        BREADCRUMB_MESH_DRAW => "MeshDraw",
        BREADCRUMB_FRAME_GRAPH_PASS => "FrameGraphPass",
        _ => "Unknown",
    }
}

fn format_crash_report_json(
    timestamp: u64,
    frame_index: u64,
    camera_position: [f32; 3],
    last_pass: &str,
    checkpoints_available: bool,
    aftermath_dll_detected: bool,
    checkpoints: &[(String, &'static str)],
) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"timestamp\": {},\n", timestamp));
    out.push_str(&format!("  \"frame_index\": {},\n", frame_index));
    out.push_str(&format!(
        "  \"camera_position\": [{:.3}, {:.3}, {:.3}],\n",
        camera_position[0], camera_position[1], camera_position[2]
    ));
    out.push_str(&format!("  \"last_pass\": \"{}\",\n", last_pass));
    out.push_str(&format!(
        "  \"checkpoints_available\": {},\n",
        checkpoints_available
    ));
    out.push_str(&format!(
        "  \"aftermath_dll_detected\": {},\n",
        aftermath_dll_detected
    ));
    out.push_str("  \"checkpoints\": [\n");
    for (index, (stage, marker)) in checkpoints.iter().enumerate() {
        let comma = if index + 1 < checkpoints.len() {
            ","
        } else {
            ""
        };
        out.push_str(&format!(
            "    {{\"stage\": \"{}\", \"marker\": \"{}\"}}{}\n",
            stage, marker, comma
        ));
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

#[cfg(target_os = "windows")]
fn probe_aftermath_dll() -> bool {
    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const i8) -> *mut std::ffi::c_void;
        fn FreeLibrary(h_lib_module: *mut std::ffi::c_void) -> i32;
    }
    const DLL_NAME: &CStr = c"GFSDK_Aftermath_Lib.x64.dll";
    unsafe {
        let handle = LoadLibraryA(DLL_NAME.as_ptr());
        if !handle.is_null() {
            let _ = FreeLibrary(handle);
            true
        } else {
            false
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn probe_aftermath_dll() -> bool {
    let _ = CStr::from_bytes_with_nul(b"GFSDK_Aftermath_Lib.x64.dll\0");
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gpu_crash_report_json_format() {
        let checkpoints = vec![(
            "TOP_OF_PIPE".to_string(),
            breadcrumb_name(BREADCRUMB_MESH_DRAW),
        )];
        let json = format_crash_report_json(
            12345,
            99,
            [1.0, 2.0, 3.0],
            "MeshDraw",
            true,
            false,
            &checkpoints,
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("json valido");
        assert_eq!(parsed["frame_index"], 99);
        assert_eq!(parsed["last_pass"], "MeshDraw");
        assert_eq!(parsed["checkpoints"][0]["marker"], "MeshDraw");
    }
}
