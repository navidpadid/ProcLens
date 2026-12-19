use criterion::{criterion_group, criterion_main, Criterion};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn fake_proc() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        &root.join("123/status"),
        "Name:\tfoo\nVmRSS:\t  1024 kB\nVmSize:\t  2048 kB\nVmSwap:\t    64 kB\nRssAnon:\t   512 kB\nRssFile:\t   256 kB\nRssShmem:\t   128 kB\n",
    );
    write(
        &root.join("123/stat"),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(
        &root.join("123/io"),
        "rchar: 1000\nwchar: 2000\nsyscr: 10\nsyscw: 20\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n",
    );
    write(
        &root.join("123/maps"),
        "00400000-0040b000 r--p 00000000 00:00 0 /usr/bin/foo\n0040b000-00410000 r-xp 0000b000 00:00 0 /usr/bin/foo\n01a00000-01a21000 rw-p 00000000 00:00 0 [heap]\n7ffd12345000-7ffd12366000 rw-p 00000000 00:00 0 [stack]\n",
    );
    write(&root.join("123/cmdline"), "/usr/bin/foo --bar\0");
    write(&root.join("123/oom_score_adj"), "0\n");
    write(&root.join("uptime"), "1000.00 0.00\n");
    write(
        &root.join("123/task/123/stat"),
        "123 (my proc) S 1 123 123 0 -1 4194304 100 0 5 0 10 20 0 0 20 0 1 0 12345 1000 100 0 0 0\n",
    );
    write(&root.join("123/task/123/status"), "Cpus_allowed_list:\t0-3\n");
    write(
        &root.join("123/net/tcp"),
        "  sl  local_address rem_address   st tx_queue:rx_queue tr tm->when retrnsmt uid timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4242 1 0000000000000000 100 0 0 10 0\n",
    );
    fs::create_dir_all(root.join("123/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[4242]", root.join("123/fd/3")).unwrap();
    dir
}

fn bench_capture_snapshot(c: &mut Criterion) {
    let proc = fake_proc();
    std::env::set_var("PROCPRISM_PROC_DIR", proc.path());
    c.bench_function("capture_snapshot", |b| {
        b.iter(|| {
            let snap =
                procprism::collector::capture_snapshot("123", procprism::collector::View::Overview)
                    .unwrap();
            criterion::black_box(snap);
        });
    });
    std::env::remove_var("PROCPRISM_PROC_DIR");
}

criterion_group!(benches, bench_capture_snapshot);
criterion_main!(benches);
