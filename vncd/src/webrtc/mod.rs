//! WebRTC view of the labwc flavor: one UDP socket for every peer, H.264
//! from screencopy frames and Opus from the `vncd` sink, both encoded by
//! ffmpeg while at least one peer is connected.
//!
//! [`WebRtc`] owns the socket on a thread of its own. Signaling adds a peer
//! with the browser's offer; datagrams go to the peer whose ICE credentials
//! and address they match, and anything else is dropped.

pub mod candidate;
pub mod capture;
pub mod encoder;
pub mod h264;
pub mod media;
pub mod ogg;

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use str0m::change::{SdpAnswer, SdpOffer};
use str0m::format::Codec;
use str0m::media::{MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::rtp::{Extension, ExtensionMap};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::sync::watch;
use tracing::{info, warn};

/// How long the socket thread waits for a datagram before it looks at
/// timers and queued media again.
const POLL: Duration = Duration::from_millis(5);

enum Cmd {
    Add(u64, Box<Rtc>, SocketAddr),
    Remove(u64),
    Video(Instant, Arc<[u8]>, bool),
    Audio(Arc<[u8]>),
}

pub struct WebRtc {
    tx: mpsc::Sender<Cmd>,
    port: u16,
    next_id: AtomicU64,
    connected: watch::Receiver<usize>,
    keyframe: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
}

impl WebRtc {
    /// Bind the UDP port on all addresses and start the socket thread.
    pub fn bind(port: u16) -> Result<Arc<Self>> {
        let socket = UdpSocket::bind(("0.0.0.0", port))
            .with_context(|| format!("cannot bind UDP port {port}"))?;
        socket.set_read_timeout(Some(POLL))?;
        let port = socket.local_addr()?.port();
        let (tx, rx) = mpsc::channel();
        let (connected_tx, connected) = watch::channel(0);
        let keyframe = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicU64::new(0));
        let mut lp = Loop {
            socket,
            rx,
            peers: Vec::new(),
            connected: connected_tx,
            keyframe: keyframe.clone(),
            dropped: dropped.clone(),
        };
        std::thread::Builder::new()
            .name("webrtc".into())
            .spawn(move || lp.run())?;
        Ok(Arc::new(Self {
            tx,
            port,
            next_id: AtomicU64::new(1),
            connected,
            keyframe,
            dropped,
        }))
    }

    /// The bound UDP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// A new peer for the browser's `offer`, reachable at `candidate`.
    pub fn add_peer(&self, offer: SdpOffer, candidate: SocketAddr) -> Result<(u64, SdpAnswer)> {
        // playout-delay 0/0 asks the browser to show each picture as soon
        // as it is decoded: frames come only when the screen changes, so a
        // jitter buffer would only add delay.
        let mut exts = ExtensionMap::standard();
        exts.set(6, Extension::PlayoutDelay);
        let mut rtc = RtcConfig::new()
            .set_ice_lite(true)
            .set_extension_map(exts)
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(Instant::now());
        let host = Candidate::host(candidate, "udp").context("bad ICE candidate")?;
        rtc.add_local_candidate(host);
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .context("cannot accept the offer")?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.tx
            .send(Cmd::Add(id, Box::new(rtc), candidate))
            .context("the WebRTC thread stopped")?;
        Ok((id, answer))
    }

    pub fn remove_peer(&self, id: u64) {
        let _ = self.tx.send(Cmd::Remove(id));
    }

    /// One H.264 access unit for every connected peer.
    pub fn send_video(&self, au: Vec<u8>) {
        let key = h264::Splitter::is_keyframe(&au);
        let _ = self.tx.send(Cmd::Video(Instant::now(), au.into(), key));
    }

    /// One 20 ms Opus packet for every connected peer.
    pub fn send_audio(&self, packet: Vec<u8>) {
        let _ = self.tx.send(Cmd::Audio(packet.into()));
    }

    /// The number of peers with a connected video track.
    pub fn connected(&self) -> watch::Receiver<usize> {
        self.connected.clone()
    }

    /// Whether a peer joined or lost a picture since the last call, so the
    /// encoder must start with a keyframe.
    pub fn take_keyframe_request(&self) -> bool {
        self.keyframe.swap(false, Ordering::SeqCst)
    }

    /// Put back a keyframe request the encoder could not serve yet.
    pub fn keyframe_later(&self) {
        self.keyframe.store(true, Ordering::SeqCst);
    }

    /// Datagrams that matched no peer.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

struct Peer {
    id: u64,
    rtc: Box<Rtc>,
    local: SocketAddr,
    video: Option<Mid>,
    audio: Option<Mid>,
    connected: bool,
    /// Set once a keyframe went out; earlier pictures cannot be decoded.
    started: Option<Instant>,
    audio_packets: u64,
}

impl Peer {
    fn sending(&self) -> bool {
        self.connected && self.video.is_some()
    }

    fn write(&mut self, mid: Mid, codec: Codec, at: Instant, ts: MediaTime, data: Arc<[u8]>) {
        let Some(mut w) = self.rtc.writer(mid) else {
            return;
        };
        if codec == Codec::H264 {
            let zero = MediaTime::from_90khz(0);
            w = w.playout_delay(zero, zero);
        }
        let pt = w
            .payload_params()
            .find(|p| {
                p.spec().codec == codec
                    && (codec != Codec::H264 || p.spec().format.packetization_mode == Some(1))
            })
            .map(|p| p.pt());
        if let Some(pt) = pt
            && let Err(e) = w.write(pt, at, ts, data)
        {
            warn!("webrtc: peer {}: cannot send {codec:?}: {e}", self.id);
        }
    }
}

struct Loop {
    socket: UdpSocket,
    rx: mpsc::Receiver<Cmd>,
    peers: Vec<Peer>,
    connected: watch::Sender<usize>,
    keyframe: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
}

impl Loop {
    fn run(&mut self) {
        let mut buf = vec![0u8; 2000];
        loop {
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.command(cmd),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }
            self.drive();
            match self.socket.recv_from(&mut buf) {
                Ok((n, source)) => self.receive(&buf[..n], source),
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(e) => warn!("webrtc: UDP receive failed: {e}"),
            }
        }
    }

    fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Add(id, rtc, local) => {
                info!("webrtc: peer {id} added");
                self.peers.push(Peer {
                    id,
                    rtc,
                    local,
                    video: None,
                    audio: None,
                    connected: false,
                    started: None,
                    audio_packets: 0,
                });
            }
            Cmd::Remove(id) => {
                self.peers.retain(|p| p.id != id);
                self.count();
            }
            Cmd::Video(at, au, key) => {
                for p in self.peers.iter_mut().filter(|p| p.sending()) {
                    if p.started.is_none() && !key {
                        continue;
                    }
                    let start = *p.started.get_or_insert(at);
                    let ts = MediaTime::from_90khz((at - start).as_micros() as u64 * 9 / 100);
                    let mid = p.video.unwrap();
                    p.write(mid, Codec::H264, at, ts, au.clone());
                }
            }
            Cmd::Audio(packet) => {
                let now = Instant::now();
                for p in self.peers.iter_mut().filter(|p| p.sending()) {
                    let Some(mid) = p.audio else { continue };
                    // 20 ms packets at 48 kHz
                    let ts = MediaTime::new(
                        p.audio_packets * 960,
                        str0m::media::Frequency::FORTY_EIGHT_KHZ,
                    );
                    p.audio_packets += 1;
                    p.write(mid, Codec::Opus, now, ts, packet.clone());
                }
            }
        }
    }

    /// Run every peer's timers and send what it queued.
    fn drive(&mut self) {
        let mut changed = false;
        let socket = &self.socket;
        let keyframe = &self.keyframe;
        self.peers.retain_mut(|p| {
            loop {
                match p.rtc.poll_output() {
                    Ok(Output::Timeout(t)) => {
                        if t <= Instant::now() {
                            let _ = p.rtc.handle_input(Input::Timeout(Instant::now()));
                            continue;
                        }
                        break true;
                    }
                    Ok(Output::Transmit(t)) => {
                        let _ = socket.send_to(&t.contents, t.destination);
                    }
                    Ok(Output::Event(e)) => match e {
                        Event::MediaAdded(m) => {
                            match m.kind {
                                MediaKind::Video => p.video = Some(m.mid),
                                MediaKind::Audio => p.audio = Some(m.mid),
                            }
                            changed = true;
                        }
                        Event::IceConnectionStateChange(s) => {
                            info!("webrtc: peer {} ICE {s:?}", p.id);
                            if s == IceConnectionState::Disconnected {
                                changed = true;
                                break false;
                            }
                        }
                        Event::Connected => {
                            p.connected = true;
                            changed = true;
                            keyframe.store(true, Ordering::SeqCst);
                        }
                        Event::KeyframeRequest(_) => keyframe.store(true, Ordering::SeqCst),
                        _ => {}
                    },
                    Err(e) => {
                        warn!("webrtc: peer {} failed: {e}", p.id);
                        changed = true;
                        break false;
                    }
                }
            }
        });
        if changed {
            self.count();
        }
    }

    fn receive(&mut self, data: &[u8], source: SocketAddr) {
        let now = Instant::now();
        for p in &mut self.peers {
            let Ok(contents) = data.try_into() else {
                break;
            };
            let input = Input::Receive(
                now,
                Receive {
                    proto: Protocol::Udp,
                    source,
                    destination: p.local,
                    contents,
                },
            );
            if p.rtc.accepts(&input) {
                let _ = p.rtc.handle_input(input);
                return;
            }
        }
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    fn count(&self) {
        let n = self.peers.iter().filter(|p| p.sending()).count();
        self.connected
            .send_if_modified(|c| std::mem::replace(c, n) != n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use str0m::media::Direction;

    /// A browser stand-in on its own UDP socket.
    struct Client {
        rtc: Rtc,
        sock: UdpSocket,
        local: SocketAddr,
    }

    impl Client {
        fn new() -> (Self, SdpOffer, str0m::change::SdpPendingOffer) {
            let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
            sock.set_read_timeout(Some(Duration::from_millis(2)))
                .unwrap();
            let local = sock.local_addr().unwrap();
            let mut rtc = RtcConfig::new()
                .clear_codecs()
                .enable_h264(true)
                .enable_opus(true, false)
                .build(Instant::now());
            rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
            let mut change = rtc.sdp_api();
            change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
            change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
            let (offer, pending) = change.apply().unwrap();
            (Self { rtc, sock, local }, offer, pending)
        }

        /// Drive the connection; returns the kinds of media received.
        fn step(&mut self, got: &mut Vec<MediaKind>) {
            loop {
                match self.rtc.poll_output().unwrap() {
                    Output::Timeout(t) => {
                        if t <= Instant::now() {
                            self.rtc
                                .handle_input(Input::Timeout(Instant::now()))
                                .unwrap();
                            continue;
                        }
                        break;
                    }
                    Output::Transmit(t) => {
                        self.sock.send_to(&t.contents, t.destination).unwrap();
                    }
                    Output::Event(Event::MediaData(d)) => {
                        let kind = self.rtc.media(d.mid).unwrap().kind();
                        got.push(kind);
                    }
                    Output::Event(_) => {}
                }
            }
            let mut buf = [0u8; 2000];
            if let Ok((n, source)) = self.sock.recv_from(&mut buf) {
                let input = Input::Receive(
                    Instant::now(),
                    Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: self.local,
                        contents: buf[..n].try_into().unwrap(),
                    },
                );
                self.rtc.handle_input(input).unwrap();
            }
        }
    }

    fn keyframe() -> Vec<u8> {
        let mut v = vec![0, 0, 0, 1, 0x09, 0xf0];
        v.extend([0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0xda]);
        v.extend([0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
        v.extend([0, 0, 0, 1, 0x65]);
        v.extend([0x88; 300]);
        v
    }

    #[test]
    fn peer_gets_video_and_sound_and_strangers_are_dropped() {
        let w = WebRtc::bind(0).unwrap();
        let server = SocketAddr::from(([127, 0, 0, 1], w.port()));
        let (mut client, offer, pending) = Client::new();
        let (id, answer) = w.add_peer(offer, server).unwrap();
        client.rtc.sdp_api().accept_answer(pending, answer).unwrap();

        let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
        stranger.send_to(b"not webrtc", server).unwrap();

        let mut got = Vec::new();
        let mut connected = w.connected();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut last = Instant::now() - Duration::from_secs(1);
        while Instant::now() < deadline
            && !(got.contains(&MediaKind::Video) && got.contains(&MediaKind::Audio))
        {
            if last.elapsed() > Duration::from_millis(20) {
                last = Instant::now();
                if *connected.borrow_and_update() > 0 {
                    w.send_video(keyframe());
                    w.send_audio(vec![0xfc, 0xff, 0xfe]);
                }
            }
            client.step(&mut got);
        }
        assert!(got.contains(&MediaKind::Video), "no video");
        assert!(got.contains(&MediaKind::Audio), "no sound");
        assert!(w.take_keyframe_request(), "a new peer needs a keyframe");
        assert!(w.dropped() >= 1);

        w.remove_peer(id);
        let deadline = Instant::now() + Duration::from_secs(2);
        while *connected.borrow() != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*connected.borrow(), 0);
    }

    #[test]
    fn port_in_use() {
        let w = WebRtc::bind(0).unwrap();
        assert!(WebRtc::bind(w.port()).is_err());
    }
}
