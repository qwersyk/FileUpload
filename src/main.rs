use std::{
    env, io,
    net::{SocketAddr, TcpStream},
    process::ExitCode,
    time::Duration,
};

use fileupload::{App, Config, router};

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(e) = run().await {
        eprintln!("FileUpload: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // Don't print dotenv errors verbatim. They can include secret values.
    if let Err(e) = dotenvy::dotenv()
        && !e.not_found()
    {
        return Err("Cannot read .env. Check the file format and permissions.".into());
    }
    let cfg = Config::load()?;
    if env::args().nth(1).as_deref() == Some("healthcheck") {
        return Ok(healthcheck(cfg.bind.port())?);
    }

    let url = cfg.site_url();
    let listener = tokio::net::TcpListener::bind(cfg.bind).await.map_err(|e| {
        if e.kind() == io::ErrorKind::AddrInUse {
            format!(
                "Port {} is in use. Set PORT in .env to a free port.",
                cfg.bind.port()
            )
        } else {
            format!("Cannot listen on {}. {e}", cfg.bind)
        }
    })?;
    let app = App::open(cfg)?;
    let worker = app.clone();
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(Duration::from_secs(300));
        loop {
            clock.tick().await;
            if let Err(e) = worker.cleanup().await {
                eprintln!("Cleanup failed: {e}");
            }
        }
    });
    eprintln!("FileUpload is ready at {url}");
    axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {},
                _ = tokio::signal::ctrl_c() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn healthcheck(port: u16) -> io::Result<()> {
    use io::{Read, Write};
    let mut stream =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if &status != b"HTTP/1.1 200" {
        return Err(io::Error::other("Unhealthy response"));
    }
    Ok(())
}
