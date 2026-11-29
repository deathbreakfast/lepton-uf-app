//! Axum + Leptos host for `lepton-uf-app` product Playwright.
//!
//! Lab-only: `with_secure(false)` cookies and `POST /api/test/seed-data`. Do not
//! copy those into a production product host (see crate README).

#![allow(clippy::print_stdout, missing_docs)]

use std::sync::Arc;

use axum::extract::FromRef;
use axum::middleware::from_fn;
use axum::routing::post;
use axum::{Extension, Router};
use axum_login::AuthManagerLayerBuilder;
use lepton_auth::services::provide_auth_services;
use lepton_host_adapter::files::{blob_stores_from_env, files_routes, FilesConfig};
use lepton_host_adapter::session_snapshot_middleware;
use lepton_uf_app_e2e::app::{shell, App};
use lepton_uf_app_e2e::boot::{boot_platform, lab_env};
use lepton_uf_app_e2e::seed::seed_data;
use leptos::prelude::*;
use leptos_axum::{generate_route_list, LeptosRoutes};
use tower_sessions::{MemoryStore, SessionManagerLayer};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    if std::env::var_os("VALENCE_OWNERSHIP_UNIFIED_FETCH").is_none() {
        std::env::set_var("VALENCE_OWNERSHIP_UNIFIED_FETCH", "0");
    }
    if std::env::var_os("VALENCE_OWNERSHIP_COLOCATE").is_none() {
        std::env::set_var("VALENCE_OWNERSHIP_COLOCATE", "0");
    }

    // Lab mock OIDC on `UF_MOCK_OIDC_URL` (default :5556; reuse if already bound).
    spawn_mock_oidc_sidecar().await?;
    // Lab SMS HTTP sink on `UF_SMS_SINK_URL` (default :8099; reuse if already bound).
    spawn_sms_sink_sidecar().await?;

    let (state, backend, auth_services, delivery) = boot_platform().await?;
    let delivery_backend = delivery.settings_backend();
    let mock_providers = Arc::new(lepton_uf_app_e2e::mock_providers::MockProviders::default());
    let leptos_options = state.leptos_options.clone();
    let addr = leptos_options.site_addr;
    let routes = generate_route_list(App);

    let session_store = MemoryStore::default();
    // Lab localhost only — production hosts must set Secure (+ HttpOnly / SameSite).
    let session_layer = SessionManagerLayer::new(session_store)
        .with_secure(false)
        .with_same_site(tower_sessions::cookie::SameSite::Lax)
        .with_name("session")
        .with_path("/");
    let auth_layer = AuthManagerLayerBuilder::new(backend, session_layer).build();

    let higgs = Arc::clone(&state.higgs);
    let state_shell = state.clone();
    let valence_router = Arc::clone(&state.valence_router);
    let auth_services_for_ctx = Arc::clone(&auth_services);
    let lab_tokens = Arc::new(lepton_uf_app_e2e::service_users::LabTokens::default());
    let lab_tokens_for_ctx = Arc::clone(&lab_tokens);
    // Lepton holds uploads in a quarantine store until the scanner clears them.
    let file_layout = blob_stores_from_env()?;
    let files_config = FilesConfig::new(state.default_backend_key.clone());

    // Device sign-in (`uf login --device`), and one bearer route a device's token can call
    // so Playwright can check which service user it acts as and that a signed-out or moved
    // device's old token is refused.
    let factory = Arc::clone(state.higgs.valence_factory());
    let public_base =
        std::env::var("UF_PUBLIC_BASE_URL").unwrap_or_else(|_| format!("http://{addr}"));
    let device_routes = lepton_host_adapter::device_signin::device_signin_routes(
        lepton_host_adapter::device_signin::DeviceSigninConfig {
            flow: Arc::new(
                lepton_auth::device_signin::LeptonDeviceFlow::with_poll_interval(
                    std::time::Duration::ZERO,
                ),
            ),
            factory: Arc::clone(&factory),
            verification_uri: format!("{}/auth/device", public_base.trim_end_matches('/')),
            trust_forwarded_for: true,
        },
    );
    let bearer_api = Router::new()
        .route("/api/test/bearer/magnon", axum::routing::get(bearer_whoami))
        .route_layer(axum::middleware::from_fn_with_state(
            lepton_identity::tokens::ApiScope::parse("magnon:read")?,
            lepton_host_adapter::require_scope,
        ))
        .layer(axum::middleware::from_fn_with_state(
            factory,
            lepton_host_adapter::bearer_middleware,
        ));

    let app = Router::new()
        .merge(device_routes)
        .merge(bearer_api)
        .merge(files_routes(file_layout, files_config))
        .route(
            "/api/test/seed-data",
            post(seed_data::<lepton_uf_app_e2e::boot::AppState>),
        )
        .route(
            "/api/test/delivery-admin",
            post(lepton_uf_app_e2e::seed::delivery_admin),
        )
        .route(
            "/api/test/service-users",
            post(lepton_uf_app_e2e::service_users::service_user_lab),
        )
        .route(
            "/api/test/person-picker",
            post(lepton_uf_app_e2e::person_picker_lab::person_picker_lab),
        )
        .merge(lepton_uf_app_e2e::mock_providers::routes())
        .route(
            "/health",
            axum::routing::get(|| async { axum::http::StatusCode::OK }),
        )
        .leptos_routes_with_context(
            &state,
            routes,
            move || {
                provide_context(Arc::clone(&higgs));
                provide_auth_services(Arc::clone(&auth_services_for_ctx));
                provide_context(Arc::clone(&delivery_backend));
                // The permission backend is read from the request's reactive owner.
                uf_product::permissions::provide_permission_backend(Arc::new(
                    lepton_uf_app_e2e::permissions::LabPermissionBackend,
                ));
                lepton_app::service_users::provide_service_user_access_backend(Arc::new(
                    lepton_uf_app_e2e::service_users::LabServiceUserAccess::new(Arc::clone(
                        &lab_tokens_for_ctx,
                    )),
                ));
            },
            move || {
                let options = LeptosOptions::from_ref(&state_shell);
                shell(options)
            },
        )
        .fallback(leptos_axum::file_and_error_handler::<
            lepton_uf_app_e2e::boot::AppState,
            _,
        >(shell))
        .layer(from_fn(session_snapshot_middleware))
        .layer(auth_layer)
        .layer(Extension(valence_router))
        .layer(Extension(mock_providers))
        .layer(Extension(lab_tokens))
        .with_state(state);

    tracing::info!(%addr, "lepton-uf-app-e2e listening");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    // Keep the delivery refresher alive for the life of the server.
    let _delivery = delivery;
    axum::serve(listener, app).await?;
    Ok(())
}

/// The actor a bearer token acts as, as JSON.
async fn bearer_whoami(
    Extension(lepton_host_adapter::BearerValence(valence)): Extension<
        lepton_host_adapter::BearerValence,
    >,
) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::to_value(valence.actor()).unwrap_or_default())
}

/// Start [`lepton_e2e::mock_oidc`] on `UF_MOCK_OIDC_URL` (default
/// `127.0.0.1:5556`), or no-op if already listening.
async fn spawn_mock_oidc_sidecar() -> anyhow::Result<()> {
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use anyhow::Context as _;
    use lepton_e2e::mock_oidc::{serve, CodeStore, DEFAULT_ISSUER};

    let issuer = lab_env("UF_MOCK_OIDC_URL", DEFAULT_ISSUER);
    let issuer = issuer.trim_end_matches('/').to_owned();

    let probe = reqwest::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()?;
    if probe
        .get(format!("{issuer}/.well-known/openid-configuration"))
        .send()
        .await
        .is_ok()
    {
        tracing::info!(issuer = %issuer, "mock OIDC already running");
        return Ok(());
    }

    let addr: SocketAddr = issuer
        .trim_start_matches("http://")
        .parse()
        .with_context(|| format!("UF_MOCK_OIDC_URL {issuer} is not http://host:port"))?;
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            tracing::info!(
                issuer = %issuer,
                "mock OIDC port in use; assuming ready"
            );
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let served = issuer.clone();
    tokio::spawn(async move {
        if let Err(e) = serve(listener, Arc::new(CodeStore::new()), served).await {
            tracing::error!(error = %e, "mock OIDC serve failed");
        }
    });

    for _ in 0..50 {
        if probe
            .get(format!("{issuer}/.well-known/openid-configuration"))
            .send()
            .await
            .is_ok()
        {
            tracing::info!(issuer = %issuer, "mock OIDC ready");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("mock OIDC did not become ready on {issuer}");
}

/// Start [`lepton_e2e::sms_sink`] on `UF_SMS_SINK_URL` (default
/// `127.0.0.1:8099`), or no-op if already listening.
async fn spawn_sms_sink_sidecar() -> anyhow::Result<()> {
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use anyhow::Context as _;
    use lepton_e2e::sms_sink::{serve, MessageStore, DEFAULT_BIND};

    let base = lab_env("UF_SMS_SINK_URL", &format!("http://{DEFAULT_BIND}"));
    let base = base.trim_end_matches('/').to_owned();
    let bind = base.trim_start_matches("http://").to_owned();

    let probe = reqwest::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()?;
    if probe
        .get(format!("{base}/v1/messages"))
        .send()
        .await
        .is_ok()
    {
        tracing::info!(%bind, "SMS sink already running");
        return Ok(());
    }

    let addr: SocketAddr = bind
        .parse()
        .with_context(|| format!("UF_SMS_SINK_URL {base} is not http://host:port"))?;
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            tracing::info!(%bind, "SMS sink port in use; assuming ready");
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    tokio::spawn(async move {
        if let Err(e) = serve(listener, Arc::new(MessageStore::new())).await {
            tracing::error!(error = %e, "SMS sink serve failed");
        }
    });

    for _ in 0..50 {
        if probe
            .get(format!("{base}/v1/messages"))
            .send()
            .await
            .is_ok()
        {
            tracing::info!(%bind, "SMS sink ready");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("SMS sink did not become ready on {bind}");
}
