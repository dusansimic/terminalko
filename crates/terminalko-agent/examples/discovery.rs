//! What Terminalko can see to connect to. Run by hand:
//!
//! ```sh
//! cargo run -p terminalko-agent --example discovery
//! ```

fn main() {
    let hosts = terminalko_agent::discover::ssh_hosts();
    println!("ssh hosts: {}", hosts.len());
    for host in hosts.iter().take(5) {
        println!("   {host}");
    }

    for runtime in [
        terminalko_config::ContainerRuntime::Podman,
        terminalko_config::ContainerRuntime::Docker,
        terminalko_config::ContainerRuntime::Toolbox,
        terminalko_config::ContainerRuntime::Distrobox,
    ] {
        let found = terminalko_agent::discover::containers_for(runtime);
        println!("{}: {} containers", runtime.nick(), found.len());
        for container in found.iter().take(4) {
            println!(
                "   {} running={} image={}",
                container.name, container.running, container.image
            );
        }
    }
}
