//! Locks a page's process in before it sees anything from the web. It can draw, compute and talk to the browser, and nothing else.

/// Folders with fonts and the libraries that read them
#[cfg(target_os = "linux")]
fn fonts() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut v: Vec<std::path::PathBuf> = ["/usr/share", "/usr/local/share/fonts", "/usr/lib", "/usr/lib64", "/lib", "/lib64", "/etc/fonts", "/etc/ld.so.cache", "/var/cache/fontconfig", "/dev/urandom", "/dev/null", "/proc/self", "/proc/meminfo", "/proc/cpuinfo", "/sys/devices/system/cpu"].map(Into::into).into();
    v.extend(home.iter().flat_map(|h| [".fonts", ".local/share/fonts", ".config/fontconfig", ".cache/fontconfig"].map(|d| h.join(d))));
    v
}

#[cfg(target_os = "linux")]
pub fn enter() -> Result<(), String> {
    use landlock::{ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr, Scope, path_beneath_rules};
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};
    let abi = ABI::V6;
    let r = Ruleset::default().set_compatibility(CompatLevel::BestEffort);
    (|| r.handle_access(AccessFs::from_all(abi))?.handle_access(AccessNet::from_all(abi))?.scope(Scope::from_all(abi))?.create()?.add_rules(path_beneath_rules(fonts(), AccessFs::from_read(abi) & !AccessFs::Execute))?.restrict_self())().map_err(|e: landlock::RulesetError| e.to_string())?;
    // No sockets, no other programs, and no hands on other processes
    #[rustfmt::skip]
    let no = [
        libc::SYS_socket, libc::SYS_connect, libc::SYS_bind, libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4, libc::SYS_execve, libc::SYS_execveat,
        libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_kill, libc::SYS_pidfd_open, libc::SYS_pidfd_getfd, libc::SYS_pidfd_send_signal,
        libc::SYS_mount, libc::SYS_umount2, libc::SYS_unshare, libc::SYS_setns, libc::SYS_chroot, libc::SYS_pivot_root, libc::SYS_bpf, libc::SYS_perf_event_open, libc::SYS_userfaultfd,
        libc::SYS_io_uring_setup, libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_kexec_load, libc::SYS_swapon, libc::SYS_reboot,
    ];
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
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            return;
        }
        let secret = std::env::temp_dir().join(format!("vein-secret-{}", std::process::id()));
        std::fs::write(&secret, "x").unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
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
