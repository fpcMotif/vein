//! Locks a page's process in before it sees anything from the web. It can draw, compute and talk to the browser, and nothing else.

/// Folders with fonts and the libraries that read them
#[cfg(target_os = "linux")]
fn fonts() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut v: Vec<std::path::PathBuf> = ["/usr/share", "/usr/local/share/fonts", "/usr/lib", "/usr/lib64", "/lib", "/lib64", "/etc/fonts", "/etc/ld.so.cache", "/var/cache/fontconfig", "/dev/urandom", "/dev/null", "/proc/self", "/proc/meminfo", "/proc/cpuinfo", "/sys/devices/system/cpu"].map(Into::into).into();
    v.extend(home.iter().flat_map(|h| [".fonts", ".local/share/fonts", ".config/fontconfig", ".cache/fontconfig"].map(|d| h.join(d))));
    v
}

/// When Landlock LSM is unavailable or only partially enforced, isolates the process inside an
/// unprivileged user + mount (+ net) namespace pivoted onto a read-only `tmpfs` containing only `fonts()`.
#[cfg(target_os = "linux")]
fn isolate_namespace() -> Result<(), String> {
    use std::ffi::CString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::ptr::null;

    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let full = libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWNET;
    if unsafe { libc::unshare(full) } != 0 && unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) } != 0 {
        // Multi-threaded caller or restricted container without unprivileged userns; seccomp still applies.
        return Ok(());
    }

    let err = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    let _ = std::fs::write("/proc/self/setgroups", b"deny");
    std::fs::write("/proc/self/uid_map", format!("{uid} {uid} 1\n")).map_err(|e| format!("uid_map: {e}"))?;
    std::fs::write("/proc/self/gid_map", format!("{gid} {gid} 1\n")).map_err(|e| format!("gid_map: {e}"))?;

    if unsafe { libc::mount(null(), c"/".as_ptr(), null(), libc::MS_REC | libc::MS_PRIVATE, null()) } != 0 {
        return Err(err("mount private /"));
    }

    let home = std::env::var_os("HOME").map(PathBuf::from);
    let stage = ["/dev/shm", "/mnt", "/tmp"]
        .into_iter()
        .find(|s| Path::new(s).is_dir() && !home.as_ref().is_some_and(|h| h.starts_with(s)))
        .unwrap_or("/tmp");
    let c_stage = CString::new(stage).map_err(|e| e.to_string())?;
    if unsafe {
        libc::mount(
            c"tmpfs".as_ptr(),
            c_stage.as_ptr(),
            c"tmpfs".as_ptr(),
            libc::MS_NOSUID | libc::MS_NODEV,
            c"size=16m,mode=0755".as_ptr().cast(),
        )
    } != 0
    {
        return Err(err("mount staging tmpfs"));
    }

    let stage_path = Path::new(stage);
    for p in fonts() {
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        let Ok(rel) = p.strip_prefix("/") else { continue };
        let dst = stage_path.join(rel);
        if meta.is_dir() {
            if std::fs::create_dir_all(&dst).is_err() {
                continue;
            }
        } else {
            if let Some(parent) = dst.parent() && std::fs::create_dir_all(parent).is_err() {
                continue;
            }
            if std::fs::File::create(&dst).is_err() {
                continue;
            }
        }
        let (Ok(c_src), Ok(c_dst)) = (
            CString::new(p.as_os_str().as_encoded_bytes()),
            CString::new(dst.as_os_str().as_encoded_bytes()),
        ) else {
            continue;
        };
        let bind_flags = if meta.is_dir() { libc::MS_BIND | libc::MS_REC } else { libc::MS_BIND };
        let _ = unsafe { libc::mount(c_src.as_ptr(), c_dst.as_ptr(), null(), bind_flags, null()) };
    }

    if let Some(h) = &home
        && let Ok(rel) = h.strip_prefix("/")
    {
        let h_dst = stage_path.join(rel);
        if h_dst.exists() {
            let _ = std::fs::set_permissions(&h_dst, std::fs::Permissions::from_mode(0o111));
        }
    }

    if unsafe { libc::chdir(c_stage.as_ptr()) } != 0 {
        return Err(err("chdir stage"));
    }
    if unsafe { libc::syscall(libc::SYS_pivot_root, c".".as_ptr(), c".".as_ptr()) } != 0 {
        return Err(err("pivot_root"));
    }
    if unsafe { libc::umount2(c".".as_ptr(), libc::MNT_DETACH) } != 0 {
        return Err(err("umount2 old root"));
    }
    if unsafe { libc::chdir(c"/".as_ptr()) } != 0 {
        return Err(err("chdir /"));
    }
    if unsafe {
        libc::mount(
            null(),
            c"/".as_ptr(),
            null(),
            libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV,
            null(),
        )
    } != 0
    {
        return Err(err("remount / read-only"));
    }

    #[repr(C)]
    struct CapHeader {
        version: u32,
        pid: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CapData {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let hdr = CapHeader { version: 0x2008_0522, pid: 0 };
    let data = [CapData { effective: 0, permitted: 0, inheritable: 0 }; 2];
    let _ = unsafe { libc::syscall(libc::SYS_capset, &hdr as *const CapHeader, data.as_ptr()) };

    Ok(())
}

#[cfg(target_os = "linux")]
pub fn enter() -> Result<(), String> {
    use landlock::{ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope, path_beneath_rules};
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};
    let abi = ABI::V6;
    let r = Ruleset::default().set_compatibility(CompatLevel::BestEffort);
    let status = (|| {
        r.handle_access(AccessFs::from_all(abi))?
            .handle_access(AccessNet::from_all(abi))?
            .scope(Scope::from_all(abi))?
            .create()?
            .add_rules(path_beneath_rules(fonts(), AccessFs::from_read(abi) & !AccessFs::Execute))?
            .restrict_self()
    })()
    .map_err(|e: landlock::RulesetError| e.to_string())?;
    if !matches!(status.ruleset, RulesetStatus::FullyEnforced) {
        isolate_namespace()?;
    }
    // No sockets, no other programs, no hands on other processes, and no filesystem mutations
    #[rustfmt::skip]
    let mut no = vec![
        libc::SYS_socket, libc::SYS_connect, libc::SYS_bind, libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4, libc::SYS_execve, libc::SYS_execveat,
        libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_kill, libc::SYS_pidfd_open, libc::SYS_pidfd_getfd, libc::SYS_pidfd_send_signal,
        libc::SYS_mount, libc::SYS_umount2, libc::SYS_unshare, libc::SYS_setns, libc::SYS_chroot, libc::SYS_pivot_root, libc::SYS_bpf, libc::SYS_perf_event_open, libc::SYS_userfaultfd,
        libc::SYS_io_uring_setup, libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_kexec_load, libc::SYS_swapon, libc::SYS_reboot,
        libc::SYS_unlinkat, libc::SYS_mkdirat, libc::SYS_renameat, libc::SYS_renameat2, libc::SYS_linkat, libc::SYS_symlinkat,
        libc::SYS_fchmod, libc::SYS_fchmodat, libc::SYS_fchown, libc::SYS_fchownat, libc::SYS_truncate,
    ];
    #[cfg(target_arch = "x86_64")]
    no.extend([
        libc::SYS_unlink,
        libc::SYS_rmdir,
        libc::SYS_mkdir,
        libc::SYS_rename,
        libc::SYS_creat,
        libc::SYS_link,
        libc::SYS_symlink,
        libc::SYS_chmod,
        libc::SYS_chown,
        libc::SYS_lchown,
    ]);
    let arch: TargetArch = std::env::consts::ARCH.try_into().map_err(|e| format!("{e}"))?;
    let filter = SeccompFilter::new(no.into_iter().map(|n| (n, vec![])).collect(), SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), arch).map_err(|e| e.to_string())?;
    let program: BpfProgram = filter.try_into().map_err(|e: seccompiler::BackendError| e.to_string())?;
    seccompiler::apply_filter_all_threads(&program).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
pub fn enter() -> Result<(), String> {
    use std::ffi::{CStr, CString, c_char, c_int};
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }
    let home = std::env::var("HOME").unwrap_or_default().replace(['"', '\\'], "");
    let rules = format!(
        r#"(version 1)
(deny default)
(allow process-info* (target self))
(allow signal (target self))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read-data file-map-executable
    (subpath "/System") (subpath "/usr/lib") (subpath "/usr/share") (subpath "/Library/Fonts") (subpath "/Library/Apple")
    (subpath "{home}/Library/Fonts") (subpath "/private/var/db/timezone") (subpath "/private/var/db/dyld")
    (literal "/") (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow mach-lookup (global-name "com.apple.fonts") (global-name "com.apple.FontObjectsServer") (global-name "com.apple.logd") (global-name "com.apple.system.notification_center"))
(allow ipc-posix-shm-read-data (ipc-posix-name "apple.shm.notification_center"))
"#
    );
    // JavaScriptCore compiles scripts to machine code. A macOS that has no such rule refuses the whole list, so then it goes without.
    let mut why = String::new();
    for more in ["(allow dynamic-code-generation)\n", ""] {
        let (rules, mut e) = (CString::new(format!("{rules}{more}")).map_err(|e| e.to_string())?, std::ptr::null_mut());
        if unsafe { sandbox_init(rules.as_ptr(), 0, &mut e) } == 0 {
            return Ok(());
        }
        why = if e.is_null() { "unknown".into() } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() };
        if !e.is_null() {
            unsafe { sandbox_free_error(e) }
        }
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    /// Runs in a process of its own, because nothing leaves the sandbox again.
    #[test]
    fn keeps_a_page_in() {
        if std::env::var_os("VEIN_LOCKED").is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "sandbox::tests::keeps_a_page_in", "--nocapture"]).env("VEIN_LOCKED", "1").output().unwrap();
            assert!(
                out.status.success(),
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }
        let secret = std::env::temp_dir().join(format!("vein-secret-{}", std::process::id()));
        std::fs::write(&secret, "x").unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();

        #[cfg(target_os = "linux")]
        {
            // Rust's libtest spawns a worker thread (`Threads: 2`), whereas `vein --page` enters the
            // sandbox single-threaded in `child::run`. Forking restores a single-threaded process so
            // `unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWNET)` + `pivot_root` is exercised end-to-end.
            let parent_pid = std::process::id() as i32;
            let pid = unsafe { libc::fork() };
            assert!(pid >= 0, "fork failed");
            if pid > 0 {
                let mut status = 0;
                unsafe { libc::waitpid(pid, &mut status, 0) };
                let _ = std::fs::remove_file(&secret);
                assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0, "sandbox child failed with status {status}");
                return;
            }
            drop(server);
            if let Err(e) = super::enter() {
                eprintln!("sandbox::enter failed: {e}");
                unsafe { libc::_exit(1) };
            }
            let mut bad = vec![];
            let mut no = |what: &str, done: bool| if done { bad.push(what.to_string()) };
            no("read a file", std::fs::read(&secret).is_ok());
            no("write a file", std::fs::write(secret.with_extension("new"), "x").is_ok());
            no("remove a file", std::fs::remove_file(&secret).is_ok());
            no("list the home folder", std::fs::read_dir(std::env::var("HOME").unwrap()).is_ok());
            no("read the users", std::fs::read("/etc/passwd").is_ok());
            no("connect", std::net::TcpStream::connect(at).is_ok());
            no("listen", std::net::TcpListener::bind("127.0.0.1:0").is_ok());
            no("start a program", std::process::Command::new("/bin/ls").output().is_ok());
            no("signal another process", unsafe { libc::kill(parent_pid, 0) } == 0);
            if std::thread::spawn(|| 1).join().ok() != Some(1) {
                bad.push("spawn a thread".into());
            }
            if !bad.is_empty() {
                eprintln!("a page could: {}", bad.join(", "));
                unsafe { libc::_exit(1) };
            }
            unsafe { libc::_exit(0) };
        }

        #[cfg(not(target_os = "linux"))]
        {
            super::enter().unwrap();
            let mut bad = vec![];
            let mut no = |what: &str, done: bool| if done { bad.push(what.to_string()) };
            no("read a file", std::fs::read(&secret).is_ok());
            no("write a file", std::fs::write(secret.with_extension("new"), "x").is_ok());
            no("remove a file", std::fs::remove_file(&secret).is_ok());
            no("list the home folder", std::fs::read_dir(std::env::var("HOME").unwrap()).is_ok());
            no("read the users", std::fs::read("/etc/passwd").is_ok());
            no("connect", std::net::TcpStream::connect(at).is_ok());
            no("listen", std::net::TcpListener::bind("127.0.0.1:0").is_ok());
            no("start a program", std::process::Command::new("/bin/ls").output().is_ok());
            no("signal another process", unsafe { libc::kill(std::os::unix::process::parent_id() as i32, 0) } == 0);
            // A thread still has to work
            assert_eq!(std::thread::spawn(|| 1).join().unwrap(), 1);
            assert!(bad.is_empty(), "a page could: {}", bad.join(", "));
        }
    }
}
