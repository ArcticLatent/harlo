//! Harlo's server.
//!
//! - `harlo-server serve [--hostname H] [--port P] [--register]` runs it until it's
//!   stopped. The password, when set, comes from `HARLO_SERVER_PASSWORD`, or with
//!   `--password-stdin` from the first line of standard input, or with
//!   `--new-password` is one the server makes up; clients send it as basic auth.
//!   `--register` records it as the background service. `--login-path` takes `PATH`
//!   from the user's login shell, for a server started by a service manager that
//!   gives it next to none. `--detach` leaves the terminal it was started in.
//! - `harlo-server service start` starts the background service unless one answers, and
//!   prints where it is; `service status` only says.
//! - `harlo-server --version` prints its version.
//! - `harlo-server confine … -- program args` is how the server starts an agent's
//!   command in the sandbox: the process confines itself, then becomes the command.

// Rust guideline compliant 2026-10-09

use std::future::IntoFuture as _;
use std::process::ExitCode;

use harlo_server::service::DETACH_FLAG;

/// The environment variable a password comes in.
const PASSWORD_VAR: &str = "HARLO_SERVER_PASSWORD";

fn main() -> ExitCode {
    let password = take_password();
    // (Before the login shell is asked, which would wait for the terminal.)
    if std::env::args_os().any(|argument| argument == DETACH_FLAG) {
        harlo_server::service::detach();
    }
    if std::env::args_os().any(|argument| argument == LOGIN_PATH_FLAG) {
        adopt_login_path();
    }
    let mut args = std::env::args_os().skip(1);
    if args
        .next()
        .is_some_and(|first| first == harlo_engine::sandbox::HELPER)
    {
        // (Back here only when the command couldn't be started.)
        return ExitCode::from(harlo_engine::sandbox::enter(args));
    }
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run(password)),
        Err(e) => fail(&format!("Couldn't start: {e}")),
    }
}

/// The password from the environment, taken out of it: the commands, MCP
/// servers and terminals the server starts for an agent inherit its
/// environment, and the password lets its holder run anything.
fn take_password() -> Option<String> {
    let password = std::env::var(PASSWORD_VAR).ok().filter(|v| !v.is_empty());
    // SAFETY: this is the first thing `main` does, before the runtime or
    // any other thread exists, so nothing else reads or writes the
    // environment at the same time.
    unsafe { std::env::remove_var(PASSWORD_VAR) };
    password
}

/// The `serve` flag that asks for the login shell's `PATH`.
const LOGIN_PATH_FLAG: &str = "--login-path";

/// The shell asked when the user's own isn't named.
const USUAL_SHELL: &str = "/bin/zsh";

/// Replaces this process's `PATH` with the user's login shell's, when the
/// shell says what it is: the commands the server starts for an agent
/// inherit it.
fn adopt_login_path() {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| USUAL_SHELL.into());
    if let Some(path) = harlo_server::service::login_path(std::path::Path::new(&shell)) {
        // SAFETY: `main` calls this before the runtime or any other thread
        // that touches the environment exists: the one that read the shell's
        // answer only reads its output. So nothing else reads or writes the
        // environment at the same time.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// The password on the first line of standard input.
fn read_password() -> Option<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).ok()?;
    let line = line.trim_end_matches(['\r', '\n']);
    (!line.is_empty()).then(|| line.to_owned())
}

/// Starts what `server` does by itself, reached at `url` from this computer.
fn begin(server: &std::sync::Arc<harlo_server::Server>, url: String) {
    let phone = std::sync::Arc::clone(&server.phone);
    let password = server.password().map(str::to_owned);
    tokio::spawn(async move { phone.attach(url, password).await });
    server.start_automations();
    server.start_telegram();
    server.start_catalog();
    server.start_refreshing();
    server.start_tidying();
    server.refresh_claude();
    server.start_local_models();
}

async fn run(mut password: Option<String>) -> ExitCode {
    let mut hostname = "127.0.0.1".to_owned();
    let mut port = 4096_u16;
    let mut register = false;
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().map(String::as_str) == Some("service") {
        return service(args.nth(1).as_deref()).await;
    }
    if matches!(args.peek().map(String::as_str), Some("-V" | "--version")) {
        println!("harlo-server {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            // (`main` did what these ask for before anything else ran.)
            "serve" | LOGIN_PATH_FLAG | DETACH_FLAG => {}
            "--register" => register = true,
            "--password-stdin" => password = read_password(),
            "--new-password" => match harlo_server::service::password() {
                Ok(new) => password = Some(new),
                Err(e) => return fail(&e),
            },
            "--hostname" => hostname = args.next().unwrap_or(hostname),
            "--port" => match args.next().map(|p| p.parse()) {
                Some(Ok(p)) => port = p,
                _ => return fail("--port needs a number."),
            },
            other => {
                return fail(&format!(
                    "Unknown argument {other}. Usage: harlo-server serve [--hostname H] [--port P] [--register] [--password-stdin|--new-password] [--login-path] [--detach] | service start|status"
                ));
            }
        }
    }
    // The other server events can contain raw provider errors. Only this
    // explicitly sanitized event goes to stderr and the service log.
    let _ = tracing::subscriber::set_global_default(reply_diagnostics(std::io::stderr));
    let places = harlo_server::Places::from_env();
    // Kept until this process ends.
    let _data = match harlo_server::service::hold(&places.database).await {
        Ok(held) => held,
        Err(e) => return fail(&e),
    };
    let server = match harlo_server::open(&places, password) {
        Ok(s) => s,
        Err(e) => return fail(&e),
    };
    let listener = match tokio::net::TcpListener::bind((hostname.as_str(), port)).await {
        Ok(l) => l,
        Err(e) => return fail(&format!("Couldn't listen on {hostname}:{port}: {e}")),
    };
    let address = listener.local_addr();
    if server.password().is_none() && !address.as_ref().is_ok_and(|a| a.ip().is_loopback()) {
        eprintln!(
            "harlo-server has no password: anyone who can reach {hostname} can run commands here. Set {PASSWORD_VAR} to give it one."
        );
    }
    let port = address.map_or(port, |a| a.port());
    println!("harlo-server listening on http://{hostname}:{port}");
    // Phone access and the registration reach this server through loopback.
    let me = if hostname == "0.0.0.0" || hostname == "::" {
        "127.0.0.1"
    } else {
        hostname.as_str()
    };
    if register {
        let registration = harlo_server::service::Registration {
            url: format!("http://{me}:{port}"),
            password: server.password().map(str::to_owned),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            pid: std::process::id(),
        };
        if let Err(e) = harlo_server::service::register(&registration) {
            return fail(&e);
        }
    }
    begin(&server, format!("http://{me}:{port}"));
    // Event streams never end by themselves, so a graceful stop alone would
    // wait for every client to leave. Requests get a moment to finish, then
    // the server exits and clients see their connections close.
    let stop = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = std::sync::Arc::clone(&stop);
    let runs = std::sync::Arc::clone(&server);
    let serving = axum::serve(listener, harlo_server::router(server))
        .with_graceful_shutdown(async move { signal.notified().await })
        .into_future();
    tokio::pin!(serving);
    let code = tokio::select! {
        result = &mut serving => Some(finished(result)),
        () = stopped() => None,
    };
    let code = if let Some(code) = code {
        code
    } else {
        // Runs go as the server does: what that breaks isn't theirs.
        runs.begin_stop();
        stop.notify_one();
        match tokio::time::timeout(STOP_GRACE, &mut serving).await {
            Ok(result) => finished(result),
            Err(_elapsed) => ExitCode::SUCCESS,
        }
    };
    if register {
        harlo_server::service::unregister();
    }
    code
}

/// Writes only the sanitized Telegram reply failure event.
fn reply_diagnostics<W>(writer: W) -> impl tracing::Subscriber
where
    W: for<'a> tracing_subscriber::fmt::MakeWriter<'a> + Send + Sync + 'static,
{
    use tracing_subscriber::{Layer as _, layer::SubscriberExt as _};

    tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_writer(writer)
            .with_ansi(false)
            .with_filter(tracing_subscriber::filter::filter_fn(|meta| {
                meta.is_event()
                    && meta.target() == "harlo_server::telegram::chat"
                    && meta.name() == "telegram.reply.failed"
            })),
    )
}

/// Ends when the server is told to stop: interrupted, or sent `TERM`.
async fn stopped() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending().await } } => {}
    }
}

/// `service start` or `service status`.
async fn service(what: Option<&str>) -> ExitCode {
    let found = match what {
        Some("start") => harlo_server::service::start().await,
        Some("status") => harlo_server::service::running()
            .await
            .ok_or_else(|| "The service isn't running.".to_owned()),
        _ => return fail("Usage: harlo-server service start|status"),
    };
    match found {
        Ok(registration) => {
            println!(
                "harlo-server {} is running at {} (process {})",
                registration.version, registration.url, registration.pid
            );
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

/// How long requests get to finish once the server is told to stop.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// The exit code for how serving ended.
fn finished(result: std::io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&format!("The server stopped: {e}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("harlo-server: {message}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    #[test]
    fn server_log_only_enables_the_sanitized_telegram_event() {
        let log = tempfile::NamedTempFile::new().expect("scratch log");
        let subscriber = super::reply_diagnostics(log.reopen().expect("log writer"));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "harlo_server::server", "private provider error");
            tracing::warn!(target: "harlo_server::telegram::chat", "private update");
            tracing::warn!(
                name: "telegram.reply.failed",
                target: "harlo_server::telegram::chat",
                reason = "provider_rejected_request",
                http_status = 401_u16,
                "Telegram private reply failed"
            );
        });
        let output = std::fs::read_to_string(log.path()).expect("logged event");
        assert_eq!(output.lines().count(), 1, "{output}");
        assert!(output.contains("Telegram private reply failed"), "{output}");
        assert!(output.contains("provider_rejected_request"), "{output}");
        assert!(output.contains("http_status=401"), "{output}");
    }
}
