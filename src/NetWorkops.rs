use std::process::Command;

// Helper to run commands, returns true on success
fn run_command(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// Helper to check if a network interface exists
fn interface_exists(name: &str) -> bool {
    Command::new("ip")
        .args(&["link", "show", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

// ==================== STEP 1: Create bridge if not exists ====================
pub fn create_bridge_if_not_exists(bridge_name: &str, bridge_ip_cidr: &str) -> bool {
    if interface_exists(bridge_name) {
        println!("Bridge {} already exists, skipping creation", bridge_name);
        return true;
    }

    println!("Creating bridge: {}", bridge_name);
    if !run_command("ip", &["link", "add", bridge_name, "type", "bridge"]) {
        eprintln!("Failed to create bridge {}", bridge_name);
        return false;
    }
    if !run_command("ip", &["addr", "add", bridge_ip_cidr, "dev", bridge_name]) {
        eprintln!("Failed to assign IP to bridge {}", bridge_name);
        return false;
    }
    if !run_command("ip", &["link", "set", bridge_name, "up"]) {
        eprintln!("Failed to bring up bridge {}", bridge_name);
        return false;
    }
    true
}

// ==================== STEP 2: Delete veth if exists ====================
pub fn delete_veth_if_exists(veth_name: &str) -> bool {
    if interface_exists(veth_name) {
        println!("Deleting existing veth: {}", veth_name);
        // Deleting one end of veth pair automatically deletes the other
        return run_command("ip", &["link", "delete", veth_name]);
    }
    println!("Veth {} does not exist, nothing to delete", veth_name);
    true
}

// ==================== STEP 3: Create veth pair ====================
pub fn create_veth_pair(veth_host: &str, veth_container: &str) -> bool {
    println!("Creating veth pair: {} <-> {}", veth_host, veth_container);
    run_command(
        "ip",
        &[
            "link", "add", veth_host, "type", "veth", "peer", "name", veth_container,
        ],
    )
}

// ==================== STEP 4: Link veth host to bridge ====================
pub fn link_veth_to_bridge(veth_host: &str, bridge_name: &str) -> bool {
    println!("Linking {} to bridge {}", veth_host, bridge_name);
    if !run_command("ip", &["link", "set", veth_host, "master", bridge_name]) {
        eprintln!("Failed to set master for {}", veth_host);
        return false;
    }
    if !run_command("ip", &["link", "set", veth_host, "up"]) {
        eprintln!("Failed to bring up {}", veth_host);
        return false;
    }
    true
}

// ==================== STEP 5: Link veth container to namespace by PID ====================
pub fn move_veth_to_ns_by_pid(veth_container: &str, pid: u32) -> bool {
    println!("Moving {} to namespace of PID {}", veth_container, pid);
    run_command(
        "ip",
        &["link", "set", veth_container, "netns", &pid.to_string()],
    )
}

// ==================== INSIDE CONTAINER FUNCTIONS ====================

// Rename veth to eth0 (call inside container after moving to namespace)
pub fn rename_interface_to_eth0(current_name: &str) -> bool {
    println!("Renaming {} to eth0", current_name);
    run_command("ip", &["link", "set", current_name, "name", "eth0"])
}

// Assign IP address to eth0 (call inside container)
pub fn assign_ip_to_eth0(ip_with_cidr: &str) -> bool {
    println!("Assigning IP {} to eth0", ip_with_cidr);
    if !run_command("ip", &["link", "set", "eth0", "up"]) {
        eprintln!("Failed to bring up eth0");
        return false;
    }
    if !run_command("ip", &["addr", "add", ip_with_cidr, "dev", "eth0"]) {
        eprintln!("Failed to assign IP to eth0");
        return false;
    }
    true
}

// Assign default gateway (call inside container)
pub fn assign_gateway(gateway_ip: &str) -> bool {
    println!("Setting default gateway to {}", gateway_ip);
    run_command("ip", &["route", "add", "default", "via", gateway_ip])
}

// Bring up loopback interface (call inside container)
pub fn bring_up_loopback() -> bool {
    println!("Bringing up loopback interface");
    run_command("ip", &["link", "set", "lo", "up"])
}

// ==================== COMBINED SETUP FUNCTIONS ====================

// Setup from HOST side (steps 1-5)
pub fn setup_host_networking(
    bridge_name: &str,
    bridge_ip_cidr: &str,
    veth_host: &str,
    veth_container: &str,
    container_pid: u32,
) -> bool {
    // Step 1: Create bridge if not exists
    if !create_bridge_if_not_exists(bridge_name, bridge_ip_cidr) {
        return false;
    }

    // Step 2: Delete old veth if exists
    delete_veth_if_exists(veth_host);

    // Step 3: Create veth pair
    if !create_veth_pair(veth_host, veth_container) {
        return false;
    }

    // Step 4: Link veth host to bridge
    if !link_veth_to_bridge(veth_host, bridge_name) {
        return false;
    }

    // Step 5: Move veth container end to container's namespace
    if !move_veth_to_ns_by_pid(veth_container, container_pid) {
        return false;
    }

    println!("Host-side networking setup complete!");
    true
}

// Setup from CONTAINER side (rename, assign IP, gateway)
pub fn setup_container_networking(
    veth_name: &str,
    ip_with_cidr: &str,
    gateway_ip: &str,
) -> bool {
    // Bring up loopback
    if !bring_up_loopback() {
        return false;
    }

    // Rename interface to eth0
    if !rename_interface_to_eth0(veth_name) {
        return false;
    }

    // Assign IP
    if !assign_ip_to_eth0(ip_with_cidr) {
        return false;
    }

    // Assign gateway
    if !assign_gateway(gateway_ip) {
        return false;
    }

    println!("Container-side networking setup complete!");
    true
}

// Enable NAT for outbound traffic
pub fn enable_nat(bridge_cidr: &str, host_interface: &str) -> bool {
    // Enable IP forwarding
    let _ = Command::new("sh")
        .arg("-c")
        .arg("echo 1 > /proc/sys/net/ipv4/ip_forward")
        .status();

    run_command(
        "iptables",
        &[
            "-t", "nat",
            "-A", "POSTROUTING",
            "-s", bridge_cidr,
            "-o", host_interface,
            "-j", "MASQUERADE",
        ],
    )
}
