//! TLS, for a browser reached at an `https://` or `wss://` address: rustls,
//! trusting the authorities this machine trusts.

use std::sync::Arc;

use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::{Error, Result};

pub(crate) fn config() -> Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if roots.is_empty() {
        return Err(Error::Config(
            "this machine names no certificate authorities to trust a TLS address in BROWSER_CMD_CDP by; \
             SSL_CERT_FILE names a file of them"
                .into(),
        ));
    }
    Ok(Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()))
}

/// The connection, once `host` has proved to be who answers on it.
pub(crate) async fn over(stream: TcpStream, host: &str) -> Result<TlsStream<TcpStream>> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|error| Error::Config(format!("BROWSER_CMD_CDP: {error}")))?;
    Ok(tokio_rustls::TlsConnector::from(config()?).connect(name, stream).await?)
}
