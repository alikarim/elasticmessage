use super::{Error, Profile, Result};
use std::{net::SocketAddr, sync::Arc};
use tokio::net::TcpStream;
use tokio_rustls::{
    TlsConnector,
    client::TlsStream,
    rustls::{
        self, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
        client::{
            WebPkiServerVerifier,
            danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        },
        pki_types::{CertificateDer, ServerName, UnixTime},
    },
};

#[derive(Debug)]
struct VerifiedLeaf {
    web: Arc<WebPkiServerVerifier>,
    pin: String,
}
impl ServerCertVerifier for VerifiedLeaf {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let proof = self.web.verify_server_cert(leaf, chain, name, ocsp, now)?;
        if !em_protocol::sha(leaf.as_ref()).eq_ignore_ascii_case(&self.pin) {
            return Err(rustls::Error::General("leaf pin mismatch".into()));
        }
        Ok(proof)
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.web.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.web.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.web.supported_verify_schemes()
    }
}
pub(super) fn config(p: &Profile) -> Result<TlsConnector> {
    p.validate()?;
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(p.ca.clone()))
        .map_err(|_| Error::Profile)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let web = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .map_err(|_| Error::Profile)?;
    let builder = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Error::Tls)?;
    let verified = match &p.pin {
        None => builder.with_webpki_verifier(web),
        Some(pin) => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(VerifiedLeaf {
                web,
                pin: pin.clone(),
            })),
    };
    let mut config = verified.with_no_client_auth();
    config.enable_early_data = false;
    // Check the complete chain, validity period and optional pin on every dial.
    config.resumption = rustls::client::Resumption::disabled();
    Ok(TlsConnector::from(Arc::new(config)))
}

fn destinations(host: &str, allow: bool, addrs: &[SocketAddr]) -> Result<()> {
    let local = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|v| v.is_loopback());
    if addrs.is_empty()
        || addrs.len() > 32
        || (!local && !allow)
        || addrs.iter().any(|a| {
            let ip = a.ip().to_canonical();
            ip.is_loopback() != local || ip.is_unspecified() || ip.is_multicast()
        })
    {
        return Err(Error::Binding);
    }
    Ok(())
}
pub(super) async fn dial(p: &Profile, config: &TlsConnector) -> Result<TlsStream<TcpStream>> {
    let (host, port) = p.endpoint()?;
    let addrs = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| Error::Network)?
        .take(33)
        .collect::<Vec<_>>();
    destinations(&host, p.allow_remote, &addrs)?;
    let tcp = TcpStream::connect(&addrs[..])
        .await
        .map_err(|_| Error::Network)?;
    if !addrs.contains(&tcp.peer_addr().map_err(|_| Error::Network)?) {
        return Err(Error::Binding);
    }
    let name = ServerName::try_from(host).map_err(|_| Error::Profile)?;
    config.connect(name, tcp).await.map_err(|_| Error::Tls)
}

#[test]
fn c03_only_one_address_class() {
    let local = "127.0.0.1:11".parse().unwrap();
    let public = "192.0.2.1:11".parse().unwrap();
    assert!(destinations("localhost", true, &[local, public]).is_err());
    assert!(destinations("test.invalid", true, &[public, local]).is_err());
    assert!(destinations("test.invalid", false, &[public]).is_err());
    assert!(destinations("test.invalid", true, &[public]).is_ok());
}
