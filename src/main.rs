use clap::Parser;
use nix::sched::{self, CloneFlags};
use std::process::Command;
mod CgroupOps;
mod NetWorkops;

use anyhow::{Context, Result};
use nix::mount::{MntFlags, MsFlags, mount, umount2};
use std::ffi::CString;
use std::fs;
use std::io::BufRead;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long, short)]
    namespace: String,

    #[arg(long = "ops", short = 'o')]
    operation: String,

    #[arg(long, short, default_value_t = 512 * 1024 * 1024)]
    max_memory: usize,

    #[arg(long, short, default_value_t = 2)]
    cpu_cores: usize,

    #[arg(long, short, default_value_t = 1024 * 1024 * 1024)]
    usage_limit: usize,
}

fn main() {
    let args = Args::parse();
    println!("Parsed arguments: {:?}", args);

    if args.operation == "child" {
        println!("In child process, sleeping for 10 seconds...");
        child_process();
        return;
    }

    let mut cgroup_ops = CgroupOps::CgroupBuilder::init(&args.namespace);

    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.arg("--namespace");
    cmd.arg("doci");
    cmd.arg("--ops");
    cmd.arg("child");
    let child = cmd.spawn().expect("Failed to spawn child process");
    let pid = child.id();
    println!("Spawned child process with PID: {}", pid);
    cgroup_ops.build();
    cgroup_ops.add_task(pid);

    std::thread::sleep(std::time::Duration::from_secs(15));
    NetWorkops::setup_host_networking(
        "br0",              // bridge name
        "172.18.0.1/16",    // bridge IP with CIDR
        "veth_h",           // veth host end
        "veth_c",           // veth container end
        pid.clone() as u32, // container PID
    );
    NetWorkops::enable_nat("172.18.0.0/16", "eth0");
    unsafe {
        libc::waitpid(pid as i32, std::ptr::null_mut(), 0);
    }
    cgroup_ops.remove();
}

fn child_process() {
    println!("In child process, sleeping for 10 seconds...");
    std::thread::sleep(std::time::Duration::from_secs(10));
    unsafe {
        let flags = CloneFlags::CLONE_NEWPID
            | CloneFlags::CLONE_NEWNS
            | CloneFlags::CLONE_NEWUTS
            | CloneFlags::CLONE_NEWIPC
            | CloneFlags::CLONE_NEWNET;

        sched::unshare(flags).expect("Failed to unshare namespaces");

        let pid = libc::fork();
        if pid == 0 {
            println!(
                "In init process of new PID namespace, sleeping for 10 seconds... pid {}",
                libc::getpid()
            );
            let rootfs = "/home/krishna-21029/Downloads/ubuntu_img";
            pivot_rootfs(rootfs).expect("pivot_rootfs failed");

            unsafe {
                let pid2 = libc::fork();
                if pid2 == 0 {
                    println!(
                        "In init process of new PID namespace, sleeping for 10 seconds... pid {}",
                        libc::getpid()
                    );
                    loop {}
                } else {
                    let stdin = std::io::stdin();
                    std::thread::sleep(std::time::Duration::from_secs(20));
                    NetWorkops::setup_container_networking("veth_c", "172.18.0.2/16", "172.18.0.1");
                    println!("Entering TTY Terminal of Container");

                    loop {
                        print!(" >>> ");
                        let mut reader = stdin.lock();
                        let mut buffer = String::new();
                        reader.read_line(&mut buffer).expect("failed to read line");
                        buffer = buffer.trim().to_string();
                        println!("Read line: {}", buffer);
                        if buffer == "exit" {
                            break;
                        }
                        buffer.split_whitespace();
                        let parts: Vec<&str> = buffer.split_whitespace().collect();
                        if parts.is_empty() {
                            continue;
                        }
                        let command = parts[0];
                        let args = &parts[1..];
                        match execute_cmd(command, args) {
                            Ok(_) => {}
                            Err(e) => {
                                eprintln!("Error executing command: {}", e)
                            }
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_secs(10));
                }
            }
        } else if pid > 0 {
            let mut status: libc::c_int = 0;
            unsafe {
                libc::waitpid(pid, &mut status as *mut libc::c_int, 0);
            }
            println!("Init process exiting.");
        } else {
            eprintln!("Fork failed");
        }
    }
}

pub fn pivot_rootfs(new_root: &str) -> Result<()> {
    mount::<str, str, str, str>(None, "/", None, MsFlags::MS_REC | MsFlags::MS_PRIVATE, None)
        .context("failed to make / private")?;
    println!(
        "current dir {} gooing dir {}",
        std::env::current_dir()?.display(),
        new_root
    );
    mount::<str, str, str, str>(
        Some(new_root),
        new_root,
        None,
        MsFlags::MS_BIND | MsFlags::MS_REC,
        None,
    )
    .context("failed to bind-mount new_root")?;

    let put_old = format!("{}/.pivot_old", new_root);
    fs::create_dir_all(&put_old).context("failed to create .pivot_old")?;

    let newroot_c = CString::new(new_root)?;
    let putold_c = CString::new(put_old.clone())?;

    let res = unsafe { libc::syscall(libc::SYS_pivot_root, newroot_c.as_ptr(), putold_c.as_ptr()) };

    if res != 0 {
        return Err(anyhow::anyhow!(
            "pivot_root syscall failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    std::env::set_current_dir("/")?;

    umount2("/.pivot_old", MntFlags::MNT_DETACH).context("failed to unmount old root")?;

    fs::remove_dir_all("/.pivot_old").context("failed to remove old root directory")?;
    mount::<str, str, str, str>(Some("proc"), "/proc", Some("proc"), MsFlags::empty(), None)
        .context("failed to mount /proc")?;

    mount_basic_fs().context("failed to mount basic fs")?;

    Ok(())
}

pub fn unmount_rootfs() -> Result<()> {
    umount2("/proc", MntFlags::MNT_DETACH).context("failed to unmount /proc")?;
    umount2("/", MntFlags::MNT_DETACH).context("failed to unmount rootfs")?;
    Ok(())
}
pub fn mount_basic_fs() -> Result<()> {
    mount::<str, str, str, str>(Some("proc"), "/proc", Some("proc"), MsFlags::empty(), None)?;
    mount::<str, str, str, str>(Some("sysfs"), "/sys", Some("sysfs"), MsFlags::empty(), None)?;
    mount::<str, str, str, str>(Some("tmpfs"), "/tmp", Some("tmpfs"), MsFlags::empty(), None)?;
    //mount::<str, str, str, str>(Some("run"), "/run", Some("run"), MsFlags::empty(), None)?;
    Ok(())
}

fn execute_cmd(cmd: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(cmd)
        .args(args)
        .stdout(
            std::fs::File::create("/logs/terminal_op.txt").context("failed to create log file")?,
        )
        .status()
        .context(format!("failed to execute command: {}", cmd))?;

    if !status.success() {
        return Err(anyhow::anyhow!(
            "command {} exited with status: {}",
            cmd,
            status
        ));
    }
    Ok(())
}
