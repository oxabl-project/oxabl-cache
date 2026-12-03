use std::process::ExitCode;

// mimalloc handles a server's many small, short-lived allocations across threads faster than the system allocator...
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The exit status when the platform's `PORT` is not a port.
const BAD_PORT: u8 = 2;

fn main() -> ExitCode {
    let var = |name| std::env::var(name).ok();
    let (server_port, server_host, port) = (var("SERVER_PORT"), var("SERVER_HOST"), var("PORT"));

    match app::config::listen::from_platform_port(server_port.as_deref(), server_host.as_deref(), port.as_deref()) {
        Ok(listen) => app::configure().with_envs(listen).run(),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(BAD_PORT)
        }
    }
}
