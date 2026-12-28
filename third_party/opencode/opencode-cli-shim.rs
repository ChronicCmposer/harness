use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value};

const DEFAULT_SERVER_URL: &str = "http://127.0.0.1:4096";
const BASIC_USERNAME: &str = "opencode";
const MAX_PASSWORD_BYTES: usize = 4096;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_LINE_BYTES: usize = 8192;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Version,
    Models { verbose: bool },
    ApiModelList { directory: String },
}

#[derive(Debug, PartialEq, Eq)]
enum CliError {
    Usage(String),
    Runtime(String),
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self::Runtime(message.into())
    }

    fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Runtime(_) => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServerUrl {
    host: String,
    port: u16,
}

impl ServerUrl {
    fn host_header(&self) -> String {
        if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn parse_command(args: &[String]) -> Result<Command, CliError> {
    match args {
        [flag] if flag == "--version" => Ok(Command::Version),
        [name] if name == "models" => Ok(Command::Models { verbose: false }),
        [name, flag] if name == "models" && flag == "--verbose" => {
            Ok(Command::Models { verbose: true })
        }
        [api, method, param_flag, param]
            if api == "api" && method == "model.list" && param_flag == "--param" =>
        {
            let directory = param
                .strip_prefix("directory=")
                .ok_or_else(|| CliError::usage("--param must have the form directory=<dir>"))?;
            if directory.is_empty() {
                return Err(CliError::usage("directory must not be empty"));
            }
            Ok(Command::ApiModelList {
                directory: directory.to_string(),
            })
        }
        _ => Err(CliError::usage("unknown arguments")),
    }
}

fn parse_server_url(raw: &str) -> Result<ServerUrl, String> {
    let (scheme, rest) = raw
        .split_once("://")
        .ok_or_else(|| "server URL must start with http://".to_string())?;
    if !scheme.eq_ignore_ascii_case("http") {
        return Err(format!(
            "unsupported server URL scheme '{scheme}'; only http is supported"
        ));
    }
    let (authority, suffix) = match rest.find(['/', '?', '#']) {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if !suffix.is_empty() && suffix != "/" {
        return Err("server URL must not contain a path, query, or fragment".to_string());
    }
    if authority.is_empty() {
        return Err("server URL is missing a host".to_string());
    }
    if authority.contains('@') {
        return Err("server URL must not include credentials".to_string());
    }
    if authority.starts_with('[') {
        return Err("IPv6 server hosts are not supported".to_string());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => {
            if port.contains(':') {
                return Err("server URL host is malformed".to_string());
            }
            if port.is_empty() {
                return Err("server URL port is missing".to_string());
            }
            if !port.chars().all(|c| c.is_ascii_digit()) {
                return Err("server URL port is not a number".to_string());
            }
            let port: u16 = port
                .parse()
                .map_err(|_| "server URL port is out of range".to_string())?;
            if port == 0 {
                return Err("server URL port must be between 1 and 65535".to_string());
            }
            (host, port)
        }
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err("server URL is missing a host".to_string());
    }
    if host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
    {
        return Err("server URL host is malformed".to_string());
    }
    Ok(ServerUrl {
        host: host.to_string(),
        port,
    })
}

fn load_password(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path)
        .map_err(|error| format!("cannot open password file {}: {error}", path.display()))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("cannot read password file metadata: {error}"))?;
    if !metadata.is_file() {
        return Err("password file is not a regular file".to_string());
    }
    if metadata.len() > (MAX_PASSWORD_BYTES + 1) as u64 {
        return Err("password file is too large".to_string());
    }
    let mut bytes = Vec::new();
    file.take((MAX_PASSWORD_BYTES + 2) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read password file: {error}"))?;
    if bytes.len() > MAX_PASSWORD_BYTES + 1 {
        return Err("password file is too large".to_string());
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if bytes.is_empty() {
        return Err("password file is empty".to_string());
    }
    if bytes.len() > MAX_PASSWORD_BYTES {
        return Err("password file is too large".to_string());
    }
    if bytes.iter().any(|byte| !(0x20..=0x7e).contains(byte)) {
        return Err("password file contains invalid characters".to_string());
    }
    Ok(bytes)
}

fn percent_encode(input: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::with_capacity(input.len());
    for &byte in input {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(byte as char);
        } else {
            output.push('%');
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    output
}

fn base64_encode(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity((input.len() + 2) / 3 * 4);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {
        let value = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | chunk[2] as u32;
        output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 6) & 63) as usize] as char);
        output.push(ALPHABET[(value & 63) as usize] as char);
    }
    let remainder = chunks.remainder();
    if remainder.len() == 1 {
        let value = (remainder[0] as u32) << 16;
        output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        output.push('=');
        output.push('=');
    } else if remainder.len() == 2 {
        let value = ((remainder[0] as u32) << 16) | ((remainder[1] as u32) << 8);
        output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 6) & 63) as usize] as char);
        output.push('=');
    }
    output
}

fn model_list_target(directory: &str) -> String {
    format!(
        "/api/model?location[directory]={}",
        percent_encode(directory.as_bytes())
    )
}

fn provider_token_ok(value: &str) -> bool {
    let value = value.trim_matches(',');
    !value.is_empty()
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn normalize_model_id(provider: &str, id: &str) -> Option<String> {
    let combined = format!("{provider}/{id}");
    let trimmed = combined.trim().trim_matches(',');
    let (provider_part, model_part) = trimmed.split_once('/')?;
    if !provider_token_ok(provider_part) {
        return None;
    }
    if model_part.is_empty()
        || !model_part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/' | '@'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn render_models(body: &[u8], verbose: bool) -> Result<String, String> {
    let payload: Value = serde_json::from_slice(body)
        .map_err(|error| format!("invalid model list JSON: {error}"))?;
    let rows = match &payload {
        Value::Object(object) => object
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| "model list response is missing a data array".to_string())?,
        Value::Array(rows) => rows,
        _ => return Err("model list response must be an object or array".to_string()),
    };
    let mut output = String::new();
    for row in rows {
        let Some(object) = row.as_object() else {
            continue;
        };
        let (Some(provider), Some(id)) = (
            object.get("providerID").and_then(Value::as_str),
            object.get("id").and_then(Value::as_str),
        ) else {
            continue;
        };
        if provider.contains('/') {
            continue;
        }
        let Some(model_id) = normalize_model_id(provider, id) else {
            continue;
        };
        output.push_str(&model_id);
        output.push('\n');
        if verbose {
            if let Some(variants) = object.get("variants").and_then(Value::as_array) {
                let mut map = Map::new();
                for variant in variants {
                    if let Some(variant_id) = variant.get("id").and_then(Value::as_str) {
                        map.insert(variant_id.to_string(), Value::Object(Map::new()));
                    }
                }
                let mut line = Map::new();
                line.insert("variants".to_string(), Value::Object(map));
                output.push_str(
                    &serde_json::to_string(&Value::Object(line))
                        .map_err(|error| format!("failed to encode variants: {error}"))?,
                );
                output.push('\n');
            }
        }
    }
    Ok(output)
}

fn execute(
    command: &Command,
    server: &ServerUrl,
    password: &[u8],
    cwd: &Path,
) -> Result<Vec<u8>, String> {
    match command {
        Command::Version => {
            let body = http_get(server, "/global/health", password)?;
            let payload: Value = serde_json::from_slice(&body)
                .map_err(|error| format!("invalid health response JSON: {error}"))?;
            let version = payload
                .get("version")
                .and_then(Value::as_str)
                .ok_or_else(|| "health response is missing a string version".to_string())?;
            Ok(format!("{version}\n").into_bytes())
        }
        Command::Models { verbose } => {
            let directory = cwd
                .to_str()
                .ok_or_else(|| "current directory is not valid UTF-8".to_string())?;
            let target = model_list_target(directory);
            let body = http_get(server, &target, password)?;
            Ok(render_models(&body, *verbose)?.into_bytes())
        }
        Command::ApiModelList { directory } => {
            let target = model_list_target(directory);
            http_get(server, &target, password)
        }
    }
}

fn http_get(server: &ServerUrl, target: &str, password: &[u8]) -> Result<Vec<u8>, String> {
    let mut stream = connect(server)?;
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|error| format!("cannot set read timeout: {error}"))?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|error| format!("cannot set write timeout: {error}"))?;
    send_request(&mut stream, server, target, password)?;
    let mut reader = BufReader::new(stream);
    let (status, headers) = read_response_headers(&mut reader)?;
    if !(200..=299).contains(&status) {
        return Err(format!("server returned HTTP {status}"));
    }
    read_response_body(&mut reader, &headers)
}

fn connect(server: &ServerUrl) -> Result<TcpStream, String> {
    let addresses = (server.host.as_str(), server.port)
        .to_socket_addrs()
        .map_err(|error| format!("cannot resolve server host {}: {error}", server.host))?;
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }
    let reason = match last_error {
        Some(error) => error.to_string(),
        None => "no addresses resolved".to_string(),
    };
    Err(format!(
        "cannot connect to {}:{}: {reason}",
        server.host, server.port
    ))
}

fn send_request(
    stream: &mut TcpStream,
    server: &ServerUrl,
    target: &str,
    password: &[u8],
) -> Result<(), String> {
    let mut credentials = Vec::with_capacity(BASIC_USERNAME.len() + password.len() + 1);
    credentials.extend_from_slice(BASIC_USERNAME.as_bytes());
    credentials.push(b':');
    credentials.extend_from_slice(password);
    let authorization = base64_encode(&credentials);
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: {}\r\nAuthorization: Basic {authorization}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        server.host_header()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("failed to send request: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("failed to send request: {error}"))
}

fn read_response_headers<R: BufRead>(
    reader: &mut R,
) -> Result<(u16, Vec<(String, String)>), String> {
    let mut total = 0usize;
    let mut status = None;
    let mut headers = Vec::new();
    loop {
        let remaining = MAX_HEADER_BYTES
            .checked_sub(total)
            .ok_or_else(|| "response headers are too large".to_string())?;
        let line = read_line_limited(reader, remaining)?;
        if line.is_empty() {
            return Err("server closed the connection before sending response headers".to_string());
        }
        total += line.len();
        let trimmed = strip_line_ending(&line);
        if status.is_none() {
            let text = std::str::from_utf8(trimmed)
                .map_err(|_| "response status line is not valid UTF-8".to_string())?;
            status = Some(parse_status_line(text)?);
            continue;
        }
        if trimmed.is_empty() {
            break;
        }
        let text = std::str::from_utf8(trimmed)
            .map_err(|_| "response header is not valid UTF-8".to_string())?;
        let (name, value) =
            text.split_once(':')
                .ok_or_else(|| "malformed response header".to_string())?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let status = status.ok_or_else(|| "response status line is missing".to_string())?;
    Ok((status, headers))
}

fn parse_status_line(line: &str) -> Result<u16, String> {
    let mut parts = line.split_whitespace();
    let version = parts
        .next()
        .ok_or_else(|| "malformed response status line".to_string())?;
    if !version.starts_with("HTTP/1.") {
        return Err("unsupported response protocol".to_string());
    }
    let code = parts
        .next()
        .ok_or_else(|| "malformed response status line".to_string())?;
    if code.len() != 3 {
        return Err("malformed response status code".to_string());
    }
    code.parse::<u16>()
        .map_err(|_| "malformed response status code".to_string())
}

fn read_response_body<R: BufRead>(
    reader: &mut R,
    headers: &[(String, String)],
) -> Result<Vec<u8>, String> {
    let chunked = headers.iter().any(|(name, value)| {
        name == "transfer-encoding"
            && value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("chunked"))
    });
    if chunked {
        return read_chunked_body(reader);
    }
    if let Some(length) = content_length(headers)? {
        if length > MAX_RESPONSE_BYTES {
            return Err("response body is too large".to_string());
        }
        let mut body = vec![0u8; length];
        reader
            .read_exact(&mut body)
            .map_err(|error| format!("failed to read response body: {error}"))?;
        return Ok(body);
    }
    read_body_to_eof(reader)
}

fn content_length(headers: &[(String, String)]) -> Result<Option<usize>, String> {
    let mut length = None;
    for (name, value) in headers {
        if name != "content-length" {
            continue;
        }
        let parsed = value
            .parse::<usize>()
            .map_err(|_| "invalid content-length header".to_string())?;
        if let Some(existing) = length {
            if existing != parsed {
                return Err("conflicting content-length headers".to_string());
            }
        } else {
            length = Some(parsed);
        }
    }
    Ok(length)
}

fn read_body_to_eof<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut limited = (&mut *reader).take((MAX_RESPONSE_BYTES + 1) as u64);
    limited
        .read_to_end(&mut body)
        .map_err(|error| format!("failed to read response body: {error}"))?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err("response body is too large".to_string());
    }
    Ok(body)
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let line = read_line_limited(reader, MAX_LINE_BYTES)?;
        if line.is_empty() {
            return Err("unexpected end of chunked response".to_string());
        }
        let trimmed = strip_line_ending(&line);
        let text = std::str::from_utf8(trimmed)
            .map_err(|_| "chunk size line is not valid UTF-8".to_string())?;
        let size_part = text.split(';').next().unwrap_or("").trim();
        if size_part.is_empty() || !size_part.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("invalid chunked response size".to_string());
        }
        let size = usize::from_str_radix(size_part, 16)
            .map_err(|_| "invalid chunked response size".to_string())?;
        if size == 0 {
            let mut trailer_bytes = 0usize;
            loop {
                let trailer = read_line_limited(reader, MAX_LINE_BYTES)?;
                if trailer.is_empty() {
                    return Err("unexpected end of chunked trailers".to_string());
                }
                trailer_bytes += trailer.len();
                if trailer_bytes > MAX_HEADER_BYTES {
                    return Err("chunked response trailers are too large".to_string());
                }
                if strip_line_ending(&trailer).is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err("response body is too large".to_string());
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|error| format!("failed to read chunk data: {error}"))?;
        let mut ending = [0u8; 2];
        reader
            .read_exact(&mut ending)
            .map_err(|error| format!("failed to read chunk terminator: {error}"))?;
        if ending != [b'\r', b'\n'] {
            return Err("invalid chunk terminator".to_string());
        }
    }
}

fn read_line_limited<R: BufRead>(reader: &mut R, limit: usize) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .map_err(|error| format!("failed to read response: {error}"))?;
        if available.is_empty() {
            return Ok(line);
        }
        if let Some(position) = available.iter().position(|&byte| byte == b'\n') {
            if line.len() + position + 1 > limit {
                return Err("response line is too long".to_string());
            }
            line.extend_from_slice(&available[..=position]);
            reader.consume(position + 1);
            return Ok(line);
        }
        let available_len = available.len();
        if line.len() + available_len > limit {
            return Err("response line is too long".to_string());
        }
        line.extend_from_slice(available);
        reader.consume(available_len);
    }
}

fn strip_line_ending(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    if end > 0 && line[end - 1] == b'\n' {
        end -= 1;
    }
    if end > 0 && line[end - 1] == b'\r' {
        end -= 1;
    }
    &line[..end]
}

#[cfg(not(test))]
fn password_file_from_env() -> Result<std::path::PathBuf, CliError> {
    let value = std::env::var_os("OPENCODE_PASSWORD_FILE")
        .ok_or_else(|| CliError::runtime("OPENCODE_PASSWORD_FILE is not set"))?;
    if value.is_empty() {
        return Err(CliError::runtime("OPENCODE_PASSWORD_FILE is empty"));
    }
    Ok(std::path::PathBuf::from(value))
}

#[cfg(not(test))]
fn server_url_from_env() -> Result<ServerUrl, CliError> {
    let raw = match std::env::var_os("OPENCODE_SERVER_URL") {
        Some(value) if !value.is_empty() => value
            .into_string()
            .map_err(|_| CliError::runtime("OPENCODE_SERVER_URL is not valid UTF-8"))?,
        _ => DEFAULT_SERVER_URL.to_string(),
    };
    parse_server_url(&raw).map_err(CliError::runtime)
}

#[cfg(not(test))]
fn collect_args() -> Result<Vec<String>, CliError> {
    std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| CliError::usage("arguments must be valid UTF-8"))
        })
        .collect()
}

#[cfg(not(test))]
fn run(args: Vec<String>) -> Result<Vec<u8>, CliError> {
    let command = parse_command(&args)?;
    let server = server_url_from_env()?;
    let password_path = password_file_from_env()?;
    let password = load_password(&password_path).map_err(CliError::runtime)?;
    let cwd = if matches!(command, Command::Models { .. }) {
        std::env::current_dir()
            .map_err(|error| CliError::runtime(format!("cannot determine current directory: {error}")))?
    } else {
        std::path::PathBuf::new()
    };
    execute(&command, &server, &password, &cwd).map_err(CliError::runtime)
}

#[cfg(not(test))]
fn report(error: &CliError) {
    match error {
        CliError::Usage(message) => {
            eprintln!("opencode-cli-shim: {message}");
            eprintln!(
                "usage: opencode-cli-shim --version | models [--verbose] | api model.list --param directory=<dir>"
            );
        }
        CliError::Runtime(message) => eprintln!("opencode-cli-shim: {message}"),
    }
}

#[cfg(not(test))]
fn main() -> std::process::ExitCode {
    match collect_args().and_then(run) {
        Ok(output) => {
            let stdout = std::io::stdout();
            let mut handle = stdout.lock();
            match handle.write_all(&output).and_then(|()| handle.flush()) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("opencode-cli-shim: failed to write stdout: {error}");
                    std::process::ExitCode::from(1)
                }
            }
        }
        Err(error) => {
            report(&error);
            std::process::ExitCode::from(error.exit_code())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempFile {
        path: PathBuf,
    }

    impl TempFile {
        fn new(contents: &[u8]) -> Self {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "opencode-cli-shim-test-{}-{id}",
                std::process::id()
            ));
            fs::write(&path, contents).expect("write temp password file");
            Self { path }
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn spawn_server(response: &[u8]) -> (ServerUrl, thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        let port = listener.local_addr().expect("mock address").port();
        let response = response.to_vec();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept mock connection");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("set mock read timeout");
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                let read = stream.read(&mut buffer).expect("read mock request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            stream.write_all(&response).expect("write mock response");
            stream.flush().expect("flush mock response");
            request
        });
        (
            ServerUrl {
                host: "127.0.0.1".to_string(),
                port,
            },
            handle,
        )
    }

    fn request_text(handle: thread::JoinHandle<Vec<u8>>) -> String {
        String::from_utf8(handle.join().expect("join mock server")).expect("request UTF-8")
    }

    fn chunked_response(body: &[u8]) -> Vec<u8> {
        let mut response =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        let mut chunks = body.chunks(7);
        if let Some(first) = chunks.next() {
            response.extend_from_slice(format!("{:X};note=first\r\n", first.len()).as_bytes());
            response.extend_from_slice(first);
            response.extend_from_slice(b"\r\n");
        }
        for chunk in chunks {
            response.extend_from_slice(format!("{:X}\r\n", chunk.len()).as_bytes());
            response.extend_from_slice(chunk);
            response.extend_from_slice(b"\r\n");
        }
        response.extend_from_slice(b"0\r\nX-Trailer: done\r\n\r\n");
        response
    }

    #[test]
    fn command_parsing_accepts_required_invocations() {
        assert_eq!(
            parse_command(&["--version".to_string()]),
            Ok(Command::Version)
        );
        assert_eq!(
            parse_command(&["models".to_string()]),
            Ok(Command::Models { verbose: false })
        );
        assert_eq!(
            parse_command(&["models".to_string(), "--verbose".to_string()]),
            Ok(Command::Models { verbose: true })
        );
        assert_eq!(
            parse_command(&[
                "api".to_string(),
                "model.list".to_string(),
                "--param".to_string(),
                "directory=/tmp/work dir".to_string(),
            ]),
            Ok(Command::ApiModelList {
                directory: "/tmp/work dir".to_string()
            })
        );
    }

    #[test]
    fn command_parsing_rejects_unknown_and_malformed_arguments() {
        for args in [
            vec![],
            vec!["--help".to_string()],
            vec!["--version".to_string(), "extra".to_string()],
            vec!["models".to_string(), "--verbose".to_string(), "extra".to_string()],
            vec!["models".to_string(), "--json".to_string()],
            vec!["api".to_string(), "model.list".to_string()],
            vec![
                "api".to_string(),
                "model.list".to_string(),
                "--param".to_string(),
            ],
            vec![
                "api".to_string(),
                "model.list".to_string(),
                "--param".to_string(),
                "path=/tmp".to_string(),
            ],
            vec![
                "api".to_string(),
                "model.list".to_string(),
                "--param".to_string(),
                "directory=".to_string(),
            ],
            vec![
                "api".to_string(),
                "model.list".to_string(),
                "--param".to_string(),
                "directory=/tmp".to_string(),
                "extra".to_string(),
            ],
        ] {
            let error = parse_command(&args).expect_err("malformed args must fail");
            assert!(matches!(error, CliError::Usage(_)), "{args:?} -> {error:?}");
        }
    }

    #[test]
    fn password_file_trims_and_validates_content() {
        let trimmed = TempFile::new(b"secret\n");
        assert_eq!(
            load_password(&trimmed.path).expect("load trimmed password"),
            b"secret"
        );
        let no_newline = TempFile::new(b"secret");
        assert_eq!(
            load_password(&no_newline.path).expect("load password without newline"),
            b"secret"
        );
        for contents in [
            b"secret\n\n".as_slice(),
            b"secret\r\n".as_slice(),
            b"secret\0".as_slice(),
            b"sec ret\n".as_slice(),
        ] {
            let file = TempFile::new(contents);
            let result = load_password(&file.path);
            if contents == b"sec ret\n" {
                assert_eq!(result.expect("printable space is allowed"), b"sec ret");
            } else {
                let error = result.expect_err("invalid password must fail");
                assert!(error.contains("invalid characters"), "{error}");
            }
        }
        for contents in [b"".as_slice(), b"\n".as_slice()] {
            let file = TempFile::new(contents);
            let error = load_password(&file.path).expect_err("empty password must fail");
            assert!(error.contains("empty"), "{error}");
        }
        let oversized = TempFile::new(&vec![b'a'; MAX_PASSWORD_BYTES + 1]);
        let error = load_password(&oversized.path).expect_err("oversized password must fail");
        assert!(error.contains("too large"), "{error}");
        let error = load_password(Path::new("/dev/null")).expect_err("non-regular must fail");
        assert!(error.contains("not a regular file"), "{error}");
        let missing = env::temp_dir().join("opencode-cli-shim-missing-password-file");
        let error = load_password(&missing).expect_err("missing file must fail");
        assert!(error.contains("cannot open password file"), "{error}");
        let secret = TempFile::new(b"topsecret\0\n");
        let error = load_password(&secret.path).expect_err("invalid secret must fail");
        assert!(!error.contains("topsecret"), "{error}");
    }

    #[test]
    fn server_url_parsing_validates_scheme_host_and_port() {
        assert_eq!(
            parse_server_url(DEFAULT_SERVER_URL),
            Ok(ServerUrl {
                host: "127.0.0.1".to_string(),
                port: 4096,
            })
        );
        assert_eq!(
            parse_server_url("http://localhost/"),
            Ok(ServerUrl {
                host: "localhost".to_string(),
                port: 80,
            })
        );
        assert_eq!(
            parse_server_url("HTTP://localhost:8080"),
            Ok(ServerUrl {
                host: "localhost".to_string(),
                port: 8080,
            })
        );
        for raw in [
            "https://127.0.0.1:4096",
            "127.0.0.1:4096",
            "http://",
            "http://user@localhost:4096",
            "http://localhost:0",
            "http://localhost:70000",
            "http://localhost:abc",
            "http://localhost:",
            "http://localhost:4096/path",
            "http://localhost:4096?x=1",
            "http://localhost:4096#frag",
            "http://[::1]:4096",
            "http://bad host:4096",
            "http://..:4096",
        ] {
            assert!(parse_server_url(raw).is_err(), "{raw} must be rejected");
        }
        assert_eq!(
            ServerUrl {
                host: "localhost".to_string(),
                port: 80
            }
            .host_header(),
            "localhost"
        );
        assert_eq!(
            ServerUrl {
                host: "localhost".to_string(),
                port: 4096
            }
            .host_header(),
            "localhost:4096"
        );
    }

    #[test]
    fn base64_and_percent_encoding_match_expected_forms() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(
            percent_encode(b"/tmp/team & (notes)"),
            "%2Ftmp%2Fteam%20%26%20%28notes%29"
        );
        assert_eq!(percent_encode(b"a-b.c_d~e"), "a-b.c_d~e");
    }

    #[test]
    fn version_fetches_health_with_basic_auth_and_prints_version() {
        let body = br#"{"version":"2.6.7"}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(&Command::Version, &server, b"secret", Path::new("/"))
            .expect("version request succeeds");
        assert_eq!(String::from_utf8(output).unwrap(), "2.6.7\n");
        let request = request_text(handle);
        assert!(request.starts_with("GET /global/health HTTP/1.1\r\n"));
        assert!(request.contains(&format!("Host: 127.0.0.1:{}\r\n", server.port)));
        assert!(request.contains(&format!(
            "Authorization: Basic {}\r\n",
            base64_encode(b"opencode:secret")
        )));
        assert!(request.contains("Accept: application/json\r\n"));
        assert!(request.contains("Connection: close\r\n"));
        assert!(request.ends_with("\r\n\r\n"));
        assert!(!request.contains("secret"));
    }

    #[test]
    fn models_plain_lists_valid_ids_and_skips_malformed_rows() {
        let body = br#"{"data":[{"providerID":"openai","id":"gpt-5"},{"providerID":"bad/prov","id":"skip"},{"providerID":"p","id":5},{"providerID":"p"},{"providerID":"custom","id":"nested/model:v1"},{"providerID":"p","id":"bad id"},{"providerID":"-bad","id":"x"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::Models { verbose: false },
            &server,
            b"secret",
            Path::new("/tmp/team & (notes)"),
        )
        .expect("plain model list succeeds");
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "openai/gpt-5\ncustom/nested/model:v1\n"
        );
        let request = request_text(handle);
        assert!(request.starts_with(
            "GET /api/model?location[directory]=%2Ftmp%2Fteam%20%26%20%28notes%29 HTTP/1.1\r\n"
        ));
    }

    #[test]
    fn models_verbose_emits_variant_metadata_after_each_model() {
        let body = br#"{"data":[{"providerID":"p","id":"a","variants":[{"id":"high"},{"id":"low"},{"id":"high"},{"name":"ignore"}]},{"providerID":"q","id":"b","variants":[]},{"providerID":"r","id":"c"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::Models { verbose: true },
            &server,
            b"secret",
            Path::new("/work"),
        )
        .expect("verbose model list succeeds");
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "p/a\n{\"variants\":{\"high\":{},\"low\":{}}}\nq/b\n{\"variants\":{}}\nr/c\n"
        );
        request_text(handle);
    }

    #[test]
    fn models_accepts_bare_array_and_empty_list() {
        let body = br#"[{"providerID":"p","id":"m"}]"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::Models { verbose: false },
            &server,
            b"secret",
            Path::new("/work"),
        )
        .expect("array model list succeeds");
        assert_eq!(String::from_utf8(output).unwrap(), "p/m\n");
        request_text(handle);

        let body = br#"{"data":[]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::Models { verbose: false },
            &server,
            b"secret",
            Path::new("/work"),
        )
        .expect("empty model list succeeds");
        assert!(output.is_empty());
        request_text(handle);
    }

    #[test]
    fn api_model_list_returns_raw_body_from_chunked_response() {
        let body = b"{\"data\":[{\"providerID\":\"p\",\"id\":\"m\"}]}\n";
        let response = chunked_response(body);
        let (server, handle) = spawn_server(&response);
        let output = execute(
            &Command::ApiModelList {
                directory: "/tmp/team & (notes)".to_string(),
            },
            &server,
            b"secret",
            Path::new("/"),
        )
        .expect("chunked api request succeeds");
        assert_eq!(output, body);
        let request = request_text(handle);
        assert!(request.starts_with(
            "GET /api/model?location[directory]=%2Ftmp%2Fteam%20%26%20%28notes%29 HTTP/1.1\r\n"
        ));
    }

    #[test]
    fn api_model_list_preserves_content_length_and_eof_bodies() {
        let body = b"raw response bytes\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::ApiModelList {
                directory: "/work".to_string(),
            },
            &server,
            b"secret",
            Path::new("/"),
        )
        .expect("content-length api request succeeds");
        assert_eq!(output, body);
        request_text(handle);

        let mut full = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let output = execute(
            &Command::ApiModelList {
                directory: "/work".to_string(),
            },
            &server,
            b"secret",
            Path::new("/"),
        )
        .expect("eof api request succeeds");
        assert_eq!(output, body);
        request_text(handle);
    }

    #[test]
    fn http_error_status_fails_without_leaking_secret() {
        let response =
            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 3\r\n\r\nno!".to_vec();
        let (server, handle) = spawn_server(&response);
        let error = execute(&Command::Version, &server, b"topsecret", Path::new("/"))
            .expect_err("401 must fail");
        assert!(error.contains("401"), "{error}");
        assert!(!error.contains("topsecret"), "{error}");
        request_text(handle);
    }

    #[test]
    fn invalid_json_and_missing_health_version_fail() {
        let (server, handle) =
            spawn_server(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nnot json");
        let error = execute(&Command::Version, &server, b"secret", Path::new("/"))
            .expect_err("invalid json must fail");
        assert!(error.contains("invalid health response JSON"), "{error}");
        request_text(handle);

        let body = b"{\"status\":\"ok\"}";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let error = execute(&Command::Version, &server, b"secret", Path::new("/"))
            .expect_err("missing version must fail");
        assert!(error.contains("missing a string version"), "{error}");
        request_text(handle);

        let body = b"not json";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        let mut full = response;
        full.extend_from_slice(body);
        let (server, handle) = spawn_server(&full);
        let error = execute(
            &Command::Models { verbose: false },
            &server,
            b"secret",
            Path::new("/work"),
        )
        .expect_err("invalid model json must fail");
        assert!(error.contains("invalid model list JSON"), "{error}");
        request_text(handle);
    }

    #[test]
    fn connect_failure_returns_error() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
        let port = listener.local_addr().expect("ephemeral address").port();
        drop(listener);
        let server = ServerUrl {
            host: "127.0.0.1".to_string(),
            port,
        };
        let error = execute(&Command::Version, &server, b"secret", Path::new("/"))
            .expect_err("connection refused must fail");
        assert!(error.contains("cannot connect"), "{error}");
        assert!(!error.contains("secret"), "{error}");
    }

    #[test]
    fn chunked_trailers_are_bounded() {
        let mut response = b"0\r\n".to_vec();
        for _ in 0..12000 {
            response.extend_from_slice(b"X-Trailer: value\r\n");
        }
        response.extend_from_slice(b"\r\n");
        let mut reader = std::io::Cursor::new(response);
        let error = read_chunked_body(&mut reader).expect_err("oversized trailers must fail");
        assert!(error.contains("trailers are too large"), "{error}");
    }

    #[test]
    fn cli_error_exit_codes_distinguish_usage_and_runtime() {
        assert_eq!(CliError::usage("bad").exit_code(), 2);
        assert_eq!(CliError::runtime("bad").exit_code(), 1);
    }
}
