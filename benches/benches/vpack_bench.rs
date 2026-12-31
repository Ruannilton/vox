use std::hint::black_box;

use gungraun::{library_benchmark, library_benchmark_group, main};
use vox_vpack::{decode_vpack_header, fnv1a_64};

#[library_benchmark]
fn bench_vpack_fnv1a_hash() -> u64 {
    let sample = black_box(b"vox-engine-profiling-suite-deterministic-payload-v1");
    black_box(fnv1a_64(sample))
}

#[library_benchmark]
fn bench_vpack_header_decode_rejects_short() -> bool {
    let bytes = black_box([0u8; 64]);
    black_box(decode_vpack_header(&bytes).is_err())
}

library_benchmark_group!(
    name = vpack_group;
    benchmarks = bench_vpack_fnv1a_hash, bench_vpack_header_decode_rejects_short
);

main!(library_benchmark_groups = vpack_group);
