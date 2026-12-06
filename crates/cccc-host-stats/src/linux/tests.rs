use super::*;

#[test]
fn memory_uses_memavailable_and_swap_has_its_own_source() {
    let (memory, swap) = memory_from_meminfo(
        "MemTotal: 8192 kB\nMemFree: 100 kB\nMemAvailable: 6144 kB\nSwapTotal: 30 kB\nSwapFree: 11 kB\n",
    );
    assert_eq!(
        memory,
        Some(HostMemory {
            total_bytes: 8_192 * 1024,
            available_bytes: 6_144 * 1024,
            basis: HostMemoryBasis::LinuxMemAvailable,
        }),
    );
    assert_eq!(
        swap,
        Some(HostSwap {
            total_bytes: 30 * 1024,
            used_bytes: 19 * 1024,
        }),
    );
    assert_eq!(
        memory_from_meminfo("MemTotal: 8192 kB\nMemFree: 100 kB\n"),
        (None, None),
    );
}

#[test]
fn proc_stat_counts_cpu_lines_excludes_guest_and_keeps_iowait_idle() {
    let stat = "cpu  10 20 30 40 50 60 70 80 400 450\ncpu0  3 5\ncpu2  7 15\nintr 123\n";
    let cpu = cpu_from_stat(stat);
    assert_eq!(cpu.logical_count, Some(2));
    let counters = cpu.counters.expect("aggregate counters");
    assert_eq!(counters.total, 360);
    assert_eq!(counters.idle, 90);
    assert!(!cpu_from_stat("cpu 1 2 3").has_counters());
    assert_eq!(
        load_from_proc("0.80 0.71 0.53 3/873 472"),
        Some(HostLoad {
            one: 0.80,
            five: 0.71,
            fifteen: 0.53,
        }),
    );
    assert!(load_from_proc("NaN 3 4").is_none());
}

#[test]
fn resolves_cgroup_v2_mount_root_and_rejects_outside_namespace() {
    let mounts = "\
33 20 0:7 / /sys/fs/cgroup/systemd rw - cgroup cgroup rw\n\
34 20 0:8 /slice /home/test\\040scope rw - cgroup2 cgroup rw\n\
35 20 0:8 /slice/sub /sub rw - cgroup2 cgroup rw\n";
    assert_eq!(
        cgroup_directory("0::/slice/sub/worker\n", mounts),
        Some((
            PathBuf::from("/home/test scope"),
            PathBuf::from("/home/test scope/sub/worker"),
        )),
    );
    assert!(cgroup_directory("0::/slice/../unrelated\n", mounts).is_none());
    assert!(cgroup_directory("0::/unrelated\n", mounts).is_none());
    assert!(
        cgroup_directory(
            "0::/slice/worker\n",
            "33 20 0:7 /.. /sys/fs/cgroup rw - cgroup2 cgroup rw\n"
        )
        .is_none()
    );
}

#[test]
fn finite_estimate_comes_from_one_limiting_visible_level() {
    let mount = tempfile::tempdir().expect("test cgroup mount");
    let ancestor = mount.path().join("ancestor");
    let leaf = ancestor.join("leaf");
    fs::create_dir_all(&leaf).expect("fixture hierarchy");
    for (dir, limit, usage, cache) in [(&leaf, 100, 90, 10), (&ancestor, 200, 198, 3)] {
        fs::write(dir.join("memory.max"), limit.to_string()).expect("limit");
        fs::write(dir.join("memory.current"), usage.to_string()).expect("usage");
        fs::write(
            dir.join("memory.stat"),
            format!("anon 1\ninactive_file {cache}\n"),
        )
        .expect("file cache");
    }
    fs::write(mount.path().join("cgroup.controllers"), "memory\n").expect("cgroup root");
    let expected = HostCgroupMemory {
        limit_bytes: 200,
        usage_bytes: 198,
        inactive_file_bytes: 3,
        headroom_estimate_bytes: 5,
        scope: HostCgroupScope::Ancestor,
    };
    assert_eq!(limiting_memory(mount.path(), &leaf), Some(expected));

    fs::write(leaf.join("cgroup.controllers"), "pids\n").expect("uncontrolled leaf");
    fs::remove_file(leaf.join("memory.max")).expect("no leaf memory controller");
    assert_eq!(limiting_memory(mount.path(), &leaf), Some(expected));

    fs::remove_file(ancestor.join("memory.stat")).expect("unreadable cache");
    assert!(limiting_memory(mount.path(), &leaf).is_none());
    fs::write(ancestor.join("memory.max"), "max\n").expect("no remaining cap");
    assert!(limiting_memory(mount.path(), &leaf).is_none());
}
