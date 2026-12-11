//! The security part of the RFB handshake on both sides of `/websockify`.
//!
//! The gateway authenticates to the VNC server itself, with `VNC_PASSWORD`,
//! and tells the browser the server needs no authentication. So noVNC never
//! asks for the weak VNC password; the web password guards the WebSocket.

use anyhow::{Context, Result, bail};
use num_bigint::BigUint;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::rfb::vnc_response;

pub const VERSION: &[u8; 12] = b"RFB 003.008\n";
const SEC_NONE: u8 = 1;
const SEC_VNC: u8 = 2;
const SEC_ARD: u8 = 30;
/// Longest reason string or key accepted from the server.
const MAX_FIELD: usize = 4096;

/// Run the version and security steps against a VNC server, as an RFB 3.8
/// client. Afterwards the stream is at ClientInit.
pub async fn authenticate<S>(s: &mut S, user: &str, password: Option<&str>) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut version = [0u8; 12];
    s.read_exact(&mut version)
        .await
        .context("no RFB greeting")?;
    let minor = std::str::from_utf8(&version)
        .ok()
        .and_then(|v| v.strip_prefix("RFB 003."))
        .and_then(|r| r.trim_end().parse::<u32>().ok())
        .with_context(|| format!("bad RFB greeting {:?}", String::from_utf8_lossy(&version)))?;
    if minor < 8 {
        bail!("VNC server speaks RFB 3.{minor}, 3.8 is needed");
    }
    s.write_all(VERSION).await?;

    let n = s.read_u8().await? as usize;
    if n == 0 {
        bail!(
            "VNC server refused the connection: {}",
            read_reason(s).await?
        );
    }
    let mut types = vec![0u8; n];
    s.read_exact(&mut types).await?;
    let chosen = [SEC_NONE, SEC_VNC, SEC_ARD]
        .into_iter()
        .find(|t| types.contains(t))
        .with_context(|| format!("VNC server offers no supported security type: {types:?}"))?;
    let password = || password.context("the VNC server wants a password and VNC_PASSWORD is unset");
    s.write_all(&[chosen]).await?;
    match chosen {
        SEC_VNC => {
            let mut challenge = [0u8; 16];
            s.read_exact(&mut challenge).await?;
            s.write_all(&vnc_response(password()?, &challenge)).await?;
        }
        SEC_ARD => ard(s, user, password()?).await?,
        _ => {}
    }
    if s.read_u32().await? != 0 {
        bail!(
            "VNC server refused authentication: {}",
            read_reason(s).await?
        );
    }
    Ok(())
}

async fn read_reason<S: AsyncRead + Unpin>(s: &mut S) -> Result<String> {
    let n = s.read_u32().await? as usize;
    if n > MAX_FIELD {
        bail!("reason of {n} bytes");
    }
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).await?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Apple Remote Desktop authentication, the only password security wayvnc
/// offers that a gateway can answer: Diffie-Hellman, then the user name and
/// password encrypted with AES-128 under the MD5 of the shared secret.
async fn ard<S>(s: &mut S, user: &str, password: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let generator = s.read_u16().await?;
    let len = s.read_u16().await? as usize;
    if len == 0 || len > MAX_FIELD {
        bail!("ARD key length {len}");
    }
    let mut prime = vec![0u8; len];
    s.read_exact(&mut prime).await?;
    let mut server_key = vec![0u8; len];
    s.read_exact(&mut server_key).await?;

    let mut private = vec![0u8; len];
    getrandom::fill(&mut private)?;
    let mut filler = [0u8; 128];
    getrandom::fill(&mut filler)?;
    let (encrypted, public) = ard_response(
        generator,
        &prime,
        &server_key,
        &private,
        user,
        password,
        filler,
    );
    s.write_all(&encrypted).await?;
    s.write_all(&public).await?;
    Ok(())
}

/// The ARD answer for a given private key and filler bytes: the encrypted
/// credentials and the client's public key, both as the server reads them.
pub fn ard_response(
    generator: u16,
    prime: &[u8],
    server_key: &[u8],
    private: &[u8],
    user: &str,
    password: &str,
    filler: [u8; 128],
) -> ([u8; 128], Vec<u8>) {
    let p = BigUint::from_bytes_be(prime);
    let x = BigUint::from_bytes_be(private);
    let public = BigUint::from(generator).modpow(&x, &p);
    let shared = BigUint::from_bytes_be(server_key).modpow(&x, &p);
    let key = ard_key(&pad(&shared, prime.len()));
    let mut creds = filler;
    put_cstr(&mut creds[..64], user);
    put_cstr(&mut creds[64..], password);
    (aes_ecb(&key, creds), pad(&public, prime.len()))
}

pub fn ard_key(shared: &[u8]) -> [u8; 16] {
    use md5::Digest;
    md5::Md5::digest(shared).into()
}

pub fn aes_ecb(key: &[u8; 16], mut data: [u8; 128]) -> [u8; 128] {
    use aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
    let cipher = aes::Aes128::new(GenericArray::from_slice(key));
    for block in data.chunks_mut(16) {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    data
}

/// At most 63 bytes of `s`, NUL-terminated.
fn put_cstr(dst: &mut [u8], s: &str) {
    let b = &s.as_bytes()[..s.len().min(63)];
    dst[..b.len()].copy_from_slice(b);
    dst[b.len()] = 0;
}

fn pad(n: &BigUint, len: usize) -> Vec<u8> {
    let b = n.to_bytes_be();
    let mut out = vec![0u8; len.saturating_sub(b.len())];
    out.extend_from_slice(&b[b.len().saturating_sub(len)..]);
    out
}

/// What the gateway sends the browser before the security type: the version.
/// After the browser's version it sends [`browser_security`].
pub fn browser_security() -> [u8; 2] {
    [1, SEC_NONE]
}

/// The security failure the browser gets when the gateway could not
/// authenticate to the VNC server: no security types and a reason.
pub fn browser_failure(reason: &str) -> Vec<u8> {
    let mut b = vec![0u8];
    b.extend_from_slice(&(reason.len() as u32).to_be_bytes());
    b.extend_from_slice(reason.as_bytes());
    b
}

/// Check the browser's version and security choice.
pub fn check_browser_version(v: &[u8]) -> Result<()> {
    if v.len() != 12 || !v.starts_with(b"RFB 003.") {
        bail!("bad RFB version from the browser");
    }
    Ok(())
}

pub fn check_browser_choice(c: u8) -> Result<()> {
    if c != SEC_NONE {
        bail!("browser chose security type {c}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    async fn server_greeting(s: &mut (impl AsyncRead + AsyncWrite + Unpin), types: &[u8]) -> u8 {
        s.write_all(VERSION).await.unwrap();
        let mut v = [0u8; 12];
        s.read_exact(&mut v).await.unwrap();
        assert_eq!(&v, VERSION);
        s.write_u8(types.len() as u8).await.unwrap();
        s.write_all(types).await.unwrap();
        s.read_u8().await.unwrap()
    }

    #[tokio::test]
    async fn none_is_preferred() {
        let (mut c, mut s) = duplex(4096);
        let srv = tokio::spawn(async move {
            let chosen = server_greeting(&mut s, &[SEC_VNC, SEC_NONE]).await;
            s.write_u32(0).await.unwrap();
            chosen
        });
        authenticate(&mut c, "root", None).await.unwrap();
        assert_eq!(srv.await.unwrap(), SEC_NONE);
    }

    async fn vnc_server(
        password: &'static str,
    ) -> (tokio::io::DuplexStream, tokio::task::JoinHandle<()>) {
        let (c, mut s) = duplex(4096);
        let h = tokio::spawn(async move {
            assert_eq!(server_greeting(&mut s, &[SEC_VNC]).await, SEC_VNC);
            let challenge = *b"0123456789abcdef";
            s.write_all(&challenge).await.unwrap();
            let mut r = [0u8; 16];
            s.read_exact(&mut r).await.unwrap();
            if r == vnc_response(password, &challenge) {
                s.write_u32(0).await.unwrap();
            } else {
                s.write_u32(1).await.unwrap();
                s.write_u32(6).await.unwrap();
                s.write_all(b"denied").await.unwrap();
            }
        });
        (c, h)
    }

    #[tokio::test]
    async fn vnc_authentication() {
        let (mut c, h) = vnc_server("secret").await;
        authenticate(&mut c, "root", Some("secret")).await.unwrap();
        h.await.unwrap();

        let (mut c, h) = vnc_server("secret").await;
        let e = authenticate(&mut c, "root", Some("wrong"))
            .await
            .unwrap_err();
        assert!(format!("{e:#}").contains("denied"), "{e:#}");
        h.await.unwrap();

        let (mut c, _h) = vnc_server("secret").await;
        let e = authenticate(&mut c, "root", None).await.unwrap_err();
        assert!(format!("{e:#}").contains("VNC_PASSWORD"), "{e:#}");
    }

    #[tokio::test]
    async fn refused_connection() {
        let (mut c, mut s) = duplex(4096);
        tokio::spawn(async move {
            s.write_all(VERSION).await.unwrap();
            let mut v = [0u8; 12];
            s.read_exact(&mut v).await.unwrap();
            s.write_all(&browser_failure("too many")).await.unwrap();
        });
        let e = authenticate(&mut c, "root", None).await.unwrap_err();
        assert!(format!("{e:#}").contains("too many"), "{e:#}");
    }

    #[tokio::test]
    async fn old_servers_are_refused() {
        let (mut c, mut s) = duplex(4096);
        s.write_all(b"RFB 003.003\n").await.unwrap();
        assert!(authenticate(&mut c, "root", None).await.is_err());
    }

    /// ARD the way wayvnc checks it: the server derives the same AES key
    /// from its own private key and decrypts the credentials.
    #[tokio::test]
    async fn ard_authentication() {
        use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
        // RFC 2409 group 2 prime is overkill for a test; a 128-bit prime
        // keeps it fast and exercises padding of short values.
        let prime: Vec<u8> = ((BigUint::from(1u8) << 127u32) - 1u8).to_bytes_be();
        let len = prime.len();
        let server_private = BigUint::from(0x1234_5678_9abc_def0u64);
        let p = BigUint::from_bytes_be(&prime);
        let server_public = pad(&BigUint::from(2u8).modpow(&server_private, &p), len);

        let (mut c, mut s) = duplex(4096);
        let (prime2, pub2) = (prime.clone(), server_public.clone());
        let srv = tokio::spawn(async move {
            assert_eq!(server_greeting(&mut s, &[19, SEC_ARD]).await, SEC_ARD);
            s.write_u16(2).await.unwrap();
            s.write_u16(len as u16).await.unwrap();
            s.write_all(&prime2).await.unwrap();
            s.write_all(&pub2).await.unwrap();
            let mut enc = [0u8; 128];
            s.read_exact(&mut enc).await.unwrap();
            let mut client_pub = vec![0u8; len];
            s.read_exact(&mut client_pub).await.unwrap();
            let shared = BigUint::from_bytes_be(&client_pub).modpow(&server_private, &p);
            let key = ard_key(&pad(&shared, len));
            let cipher = aes::Aes128::new(GenericArray::from_slice(&key));
            for block in enc.chunks_mut(16) {
                cipher.decrypt_block(GenericArray::from_mut_slice(block));
            }
            s.write_u32(0).await.unwrap();
            enc
        });
        authenticate(&mut c, "doro", Some("s3cret")).await.unwrap();
        let creds = srv.await.unwrap();
        assert_eq!(&creds[..5], b"doro\0");
        assert_eq!(&creds[64..71], b"s3cret\0");
    }

    #[test]
    fn long_credentials_are_cut_at_63_bytes() {
        let mut b = [0xffu8; 64];
        put_cstr(&mut b, &"x".repeat(100));
        assert_eq!(&b[..63], [b'x'; 63].as_slice());
        assert_eq!(b[63], 0);
    }

    #[test]
    fn padding() {
        assert_eq!(pad(&BigUint::from(1u8), 4), [0, 0, 0, 1]);
        assert_eq!(pad(&BigUint::from(0x0102u16), 2), [1, 2]);
    }

    #[test]
    fn browser_messages() {
        assert_eq!(browser_security(), [1, 1]);
        assert_eq!(browser_failure("no"), [0, 0, 0, 0, 2, b'n', b'o']);
        assert!(check_browser_version(b"RFB 003.008\n").is_ok());
        assert!(check_browser_version(b"GET / HTTP/1").is_err());
        assert!(check_browser_choice(1).is_ok());
        assert!(check_browser_choice(2).is_err());
    }
}
