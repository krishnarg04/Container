use std::fs;
use std::env;
use nix;

enum CgroupsParams {
    Memory(MemoryParams),
    Cpu,
    Pids,
}
pub struct CgroupBuilder {
    namespace: String,
    abs_path: String,
    ops: Vec<CgroupsParams>,
    tasks: Vec<u32>,
}

struct MemoryParams {
    max_memory: String,
}


impl MemoryParams {
    pub fn new() -> Self {
        MemoryParams {
            max_memory: "max".to_string(),
        }
    }

    pub fn set_max_memory(&mut self, max_memory: &str) {
        self.max_memory = max_memory.to_string();
    }
}


impl CgroupBuilder {
    pub fn init(namespace: &str) -> Self {
        let base_path = "/sys/fs/cgroup";
        let abs_path = format!("{}/{}", base_path, namespace);
        CgroupBuilder {
            namespace: namespace.to_string(),
            abs_path,
            ops: Vec::new(),
            tasks: Vec::new(),
        }
    }
    pub fn memeory() -> MemoryParams {
        MemoryParams::new()
    }

    pub fn add_memory_op(&mut self, mem_params: MemoryParams) {
        self.ops.push(CgroupsParams::Memory(mem_params));
    }

    fn get_abs_file_path(&self, file_name: &str) -> String {
        format!("{}/{}", self.abs_path, file_name)
    }
    pub fn add_task(&mut self, pid: u32) {

        println!(" name  dire {}", self.get_abs_file_path("cgroup.procs"));
        fs::write(&self.get_abs_file_path("cgroup.procs"), pid.to_string()).expect("error while adding task to cgroup");
        println!("Adding PID {} to cgroup {}", pid, self.namespace);
    }

    pub fn kill_task(&mut self, pid: u32) {
        self.tasks.retain(|&x| x != pid);
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), nix::sys::signal::Signal::SIGKILL).expect("error while killing task in cgroup");
        println!("Removing PID {} from cgroup {}", pid, self.namespace);

        }

    pub fn build(&mut self) {
        if !fs::exists(&self.abs_path).expect("error while checking dir {}" ) {
            fs::create_dir(&self.abs_path).expect("error while creating dir {}");
        }
        println!("cgroup created at {}", self.abs_path);
    }

    pub fn remove(&mut self) {
        if fs::exists(&self.abs_path).expect("error while checking dir {}" ) {
            fs::remove_dir(&self.abs_path).expect("error while removing dir {}");
        }
        println!("cgroup removed at {}", self.abs_path);
    }
}