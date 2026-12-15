use std::collections::BTreeMap;
use std::num::NonZeroU16;

use laravel::config::Section;

// what only the HTTP driver has; the wait for an answer, the putting aside and the signature come from the core
#[derive(Debug, Clone, Section)]
pub struct RpcHttp {
    #[env("RPC_HTTP_ROUTE_PATTERN", default = "{service}/rpc/{version}/{message}")]
    pub route_pattern: String,
    #[env("RPC_HTTP_HOST")]
    pub host: Option<String>,
    #[env("RPC_HTTP_PORT")]
    pub port: Option<NonZeroU16>,
    #[env("RPC_HTTP_MAX_BODY_SIZE", default = 2_097_152)]
    pub max_body_size: usize,
    hosts: BTreeMap<String, String>,
}

impl RpcHttp {
    // the address of a service this one calls, such as `http://iam.svc`
    pub fn service(&mut self, name: impl Into<String>, host: impl Into<String>) -> &mut Self {
        self.hosts.insert(name.into(), host.into());

        self
    }

    pub fn host(&self, service: &str) -> Option<&str> {
        self.hosts.get(service).map(String::as_str)
    }

    pub fn path(&self, service: &str, version: &str, message: &str) -> String {
        let path = self
            .route_pattern
            .replace("{service}", service)
            .replace("{version}", version)
            .replace("{message}", message);

        format!("/{}", path.trim_start_matches('/'))
    }
}
