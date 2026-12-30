// This bench binary links insim_core's full dependency set but only exercises
// the codepages functions, so unused_crate_dependencies fires for the rest.
#![allow(
    missing_docs,
    missing_debug_implementations,
    unused_results,
    unused_crate_dependencies
)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use insim_core::string::codepages::{
    Codepage, to_lossy_bytes, to_lossy_string, to_lossy_string_with_split,
};

fn bench_to_lossy_string(c: &mut Criterion) {
    let mut group = c.benchmark_group("to_lossy_string");

    let ascii = b"Hello world!";
    group.bench_function("ascii", |b| b.iter(|| to_lossy_string(black_box(ascii))));

    let ascii_coloured = b"^7Player ^1Name ^8[TAG]";
    group.bench_function("ascii_coloured", |b| {
        b.iter(|| to_lossy_string(black_box(ascii_coloured)))
    });

    let mixed: &[u8] = &[
        94, // ^
        69, // E
        248, 94, // ^
        67, // C
        248, 94, // ^
        76, // L
        248,
    ];
    group.bench_function("mixed_codepages", |b| {
        b.iter(|| to_lossy_string(black_box(mixed)))
    });

    // Multi-codepage LFS chat-like payload (Latin + European + Cyrillic)
    let multi_chat = b"^7Player ^E\xec\x9a ^7: ^C\xcf\xf0\xe8\xe2\xe5\xf2 ^8world!";
    group.bench_function("multi_chat", |b| {
        b.iter(|| to_lossy_string(black_box(multi_chat)))
    });

    group.finish();
}

fn bench_to_lossy_string_with_split(c: &mut Criterion) {
    let mut group = c.benchmark_group("to_lossy_string_with_split");

    let ascii_coloured = b"^7Player 1 ^7: ^8Hello everyone!";
    group.bench_function("ascii_coloured", |b| {
        b.iter(|| {
            to_lossy_string_with_split(
                black_box(ascii_coloured),
                black_box(15),
                black_box(Codepage::Latin),
            )
        })
    });

    let mixed = b"^7Player ^E\xec ^7: ^8cr\x9a^E\xe8";
    group.bench_function("mixed_codepages", |b| {
        b.iter(|| {
            to_lossy_string_with_split(black_box(mixed), black_box(17), black_box(Codepage::Latin))
        })
    });

    group.finish();
}

fn bench_to_lossy_bytes(c: &mut Criterion) {
    let mut group = c.benchmark_group("to_lossy_bytes");

    let ascii = "Hello world!";
    group.bench_function("ascii", |b| b.iter(|| to_lossy_bytes(black_box(ascii))));

    let ascii_coloured = "^7Player ^1Name ^8[TAG]";
    group.bench_function("ascii_coloured", |b| {
        b.iter(|| to_lossy_bytes(black_box(ascii_coloured)))
    });

    let simple = "《TEST》Árvíztűrő tükörfúrógép";
    group.bench_function("simple", |b| b.iter(|| to_lossy_bytes(black_box(simple))));

    let complex = "Hello Привет こんにちは 世界 Árvíztűrő tükörfúrógép World!";
    group.bench_function("complex", |b| b.iter(|| to_lossy_bytes(black_box(complex))));

    group.finish();
}

criterion_group!(
    benches,
    bench_to_lossy_string,
    bench_to_lossy_string_with_split,
    bench_to_lossy_bytes
);
criterion_main!(benches);
