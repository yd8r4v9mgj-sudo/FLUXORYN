use std::net::SocketAddr;
use std::time::Duration;

use fluxoryn::{build_state, config::Config, connect_db, migrate, routes};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

fn init_tracing(json: bool) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,fluxoryn=info,tower_http=info,sqlx=warn"));
    let registry = tracing_subscriber::registry().with(filter);
    if json {
        registry
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .flatten_event(true)
                    .with_current_span(false),
            )
            .init();
    } else {
        registry.with(tracing_subscriber::fmt::layer()).init();
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    init_tracing(cfg.log_json);

    // `fluxoryn migrate` applies migrations and exits (Railway pre-deploy command).
    if std::env::args().nth(1).as_deref() == Some("migrate") {
        let pool = connect_db(&cfg).await?;
        migrate(&pool).await?;
        tracing::info!("migrations applied");
        return Ok(());
    }

    let port = cfg.port;
    let instance = cfg.instance_id.clone();
    let (state, shutdown_tx) = build_state(cfg).await?;
    let runner = state.runner.clone();
    let app = routes::router(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, %instance, "FLUXORYN backend listening");

    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            tracing::info!("shutdown signal received; handing over runs");
            let _ = shutdown_tx.send(true);
            // Give local runs time to flush and release their leases so another
            // replica resumes them within seconds.
            runner.drain(Duration::from_secs(8)).await;
        })
        .await?;
    tracing::info!("bye");
    Ok(())
}
