//! The port a platform names in `PORT`, such as a container platform or Laravel Cloud.

/// The `SERVER_*` variables to set from `PORT` when `SERVER_PORT` is unset: the port, and `::`
/// as the address unless `SERVER_HOST` names one, so the app answers on IPv4 and IPv6. An explicit
/// `SERVER_PORT` wins, and an empty variable counts as unset.
///
/// # Errors
///
/// A `PORT` that is not a number from 1 to 65535: the app does not start on a port it was not given.
pub fn from_platform_port(
    server_port: Option<&str>,
    server_host: Option<&str>,
    port: Option<&str>,
) -> Result<Vec<(&'static str, String)>, String> {
    let (None, Some(port)) = (set(server_port), set(port)) else {
        return Ok(Vec::new());
    };
    let port: u16 = port
        .parse()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| "PORT must be a number from 1 to 65535".to_owned())?;

    let mut vars = vec![("SERVER_PORT", port.to_string())];
    if set(server_host).is_none() {
        vars.push(("SERVER_HOST", "::".to_owned()));
    }

    Ok(vars)
}

fn set(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}
