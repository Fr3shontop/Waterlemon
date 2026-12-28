//! The Mojang session server.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::http::StatusCode;
use ureq::tls::{RootCerts, TlsConfig};
use uuid::Uuid;
use waterlemon_common::{GameProfile, ProfileProperty};

/// The official address that lists the current addresses of Mojang services.
pub const DISCOVERY_URL: &str = "https://discovery.minecraftservices.com/minecraft/client";

/// Time for one request. A login needs at most two, which fits in the time that
/// a client waits for it.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Real answers have a few kilobytes.
const MAX_RESPONSE_BYTES: u64 = 256 * 1024;

/// Why it is not known whether a player is genuine.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the session server cannot be reached: {0}")]
    Request(#[from] ureq::Error),
    #[error("the session server answered with the unexpected status {0}")]
    Status(StatusCode),
}

/// Asks Mojang whether players are who they claim to be.
pub struct SessionService {
    agent: Agent,
    discovery_url: String,
    /// Known after the first successful discovery.
    verify_url: Mutex<Option<String>>,
}

impl SessionService {
    /// Does not connect yet. Use [`DISCOVERY_URL`] outside of tests.
    pub fn new(discovery_url: &str) -> Self {
        let tls = TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            // A secure discovery must not lead to an insecure service.
            .https_only(discovery_url.starts_with("https://"))
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Self {
            agent,
            discovery_url: discovery_url.to_owned(),
            verify_url: Mutex::new(None),
        }
    }

    /// Returns the profile of a player who confirmed joining the server with
    /// this hash, or `None` if nobody did.
    ///
    /// Blocks for up to 20 seconds, so do not call it on an async thread.
    pub fn verify(
        &self,
        name: &str,
        server_hash: &str,
    ) -> Result<Option<GameProfile>, SessionError> {
        let verify_url = self.discover()?;
        let result = self.has_joined(&verify_url, name, server_hash);
        if result.is_err() {
            // The service may have moved, so the next login asks where it is.
            *self.verify_url() = None;
        }
        result
    }

    fn discover(&self) -> Result<String, SessionError> {
        let known = self.verify_url().clone();
        if let Some(url) = known {
            return Ok(url);
        }
        let response = self.agent.get(&self.discovery_url).call()?;
        let url = read_json::<DiscoveryResponse>(response)?
            .discovery
            .session
            .endpoints
            .verify
            .uri;
        *self.verify_url() = Some(url.clone());
        Ok(url)
    }

    fn has_joined(
        &self,
        verify_url: &str,
        name: &str,
        server_hash: &str,
    ) -> Result<Option<GameProfile>, SessionError> {
        let response = self
            .agent
            .get(verify_url)
            .query("username", name)
            .query("serverId", server_hash)
            .call()?;
        match response.status() {
            StatusCode::OK => {
                let response: HasJoinedResponse = read_json(response)?;
                Ok(Some(GameProfile {
                    id: response.id,
                    name: name.to_owned(),
                    properties: response.properties,
                }))
            }
            StatusCode::NO_CONTENT => Ok(None),
            status => Err(SessionError::Status(status)),
        }
    }

    fn verify_url(&self) -> MutexGuard<'_, Option<String>> {
        self.verify_url
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn read_json<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, ureq::Error> {
    response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_json()
}

#[derive(Deserialize)]
struct HasJoinedResponse {
    id: Uuid,
    #[serde(default)]
    properties: Vec<ProfileProperty>,
}

#[derive(Deserialize)]
struct DiscoveryResponse {
    discovery: Discovery,
}

#[derive(Deserialize)]
struct Discovery {
    session: Service,
}

#[derive(Deserialize)]
struct Service {
    endpoints: Endpoints,
}

#[derive(Deserialize)]
struct Endpoints {
    verify: Endpoint,
}

#[derive(Deserialize)]
struct Endpoint {
    uri: String,
}
