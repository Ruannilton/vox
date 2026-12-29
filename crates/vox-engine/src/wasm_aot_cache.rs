use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;

use tracing::{info, warn};
use vox_vpack::fnv1a_64;
use wasmtime::{Engine, Module};

pub const DEFAULT_WASM_AOT_CACHE_DIR: &str = "cache/wasm";
const AOT_MAGIC: [u8; 4] = *b"VXCW";

pub fn load_or_compile_module(
    engine: &Engine,
    cache_dir: &Path,
    label: &str,
    wasm_bytes: &[u8],
) -> Result<(Module, bool), String> {
    let _zone = vox_tracy::zone_span("wasm_ecs_aot_load");
    let cache_key = compute_aot_cache_key(engine, wasm_bytes);
    let cache_path = cache_dir.join(format!("{:016x}.cwasm", cache_key));

    if let Ok(raw) = fs::read(&cache_path)
        && raw.len() > 8
        && raw[0..4] == AOT_MAGIC
        && let Some(crc_bytes) = raw.get(4..8).and_then(|slice| <[u8; 4]>::try_from(slice).ok())
    {
        let expected_crc = u32::from_le_bytes(crc_bytes);
        let payload = &raw[8..];
        let actual_crc = crc32fast_hash(payload);
        if actual_crc == expected_crc {
            match unsafe { Module::deserialize(engine, payload) } {
                Ok(module) => return Ok((module, true)),
                Err(error) => {
                    warn!(
                        "WASM AOT: cache '{}' incompativel ({}), recompilando",
                        cache_path.display(),
                        error
                    );
                }
            }
        } else {
            warn!(
                "WASM AOT: CRC32 divergente em '{}', recompilando",
                cache_path.display()
            );
        }
    }

    let module = Module::new(engine, wasm_bytes)
        .map_err(|error| format!("falha ao compilar '{}': {}", label, error))?;

    if let Ok(serialized) = module.serialize() {
        let crc = crc32fast_hash(&serialized);
        let mut envelope = Vec::with_capacity(8 + serialized.len());
        envelope.extend_from_slice(&AOT_MAGIC);
        envelope.extend_from_slice(&crc.to_le_bytes());
        envelope.extend_from_slice(&serialized);
        let _ = fs::create_dir_all(cache_dir);
        let tmp_path = cache_dir.join(format!("{:016x}.cwasm.tmp", cache_key));
        if fs::write(&tmp_path, &envelope).is_ok() {
            let _ = fs::rename(&tmp_path, &cache_path);
            info!("WASM AOT: gravado '{}'", cache_path.display());
        }
    }

    Ok((module, false))
}

fn compute_aot_cache_key(engine: &Engine, wasm_bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    fnv1a_64(wasm_bytes).hash(&mut hasher);
    engine.precompile_compatibility_hash().hash(&mut hasher);
    hasher.finish()
}

fn crc32fast_hash(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use wasmtime::Config;

    use super::*;

    #[test]
    fn aot_cache_miss_then_fast_hit_and_corruption_fallback() {
        let dir = std::env::temp_dir().join("vox_test_aot_cache");
        let _ = fs::remove_dir_all(&dir);

        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg).unwrap();
        let wasm = wat::parse_str(r#"(module (func (export "f") (result i32) (i32.const 7)))"#)
            .unwrap();

        let (_, hit1) = load_or_compile_module(&engine, &dir, "test:aot", &wasm).unwrap();
        assert!(!hit1);

        let start = Instant::now();
        let (_, hit2) = load_or_compile_module(&engine, &dir, "test:aot", &wasm).unwrap();
        let hit_ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(hit2);
        assert!(hit_ms < 25.0, "AOT hit demorou {:.3} ms", hit_ms);

        let key = compute_aot_cache_key(&engine, &wasm);
        let cwasm_path = dir.join(format!("{:016x}.cwasm", key));
        fs::write(&cwasm_path, b"VXCW\x00\x00\x00\x00corrupted").unwrap();
        let (_, hit3) = load_or_compile_module(&engine, &dir, "test:aot", &wasm).unwrap();
        assert!(!hit3);

        let _ = fs::remove_dir_all(&dir);
    }
}
