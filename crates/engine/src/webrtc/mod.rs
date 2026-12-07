mod turn;

use crate::Cancellation;
use anyhow::{Result, ensure};
use opus1::{Application, Bitrate, Channels, OpusDecoder, OpusEncoder, SampleRate};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, CandidateKind, Event, Input, Output, Rtc};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::{MissedTickBehavior, interval, sleep_until, timeout};
use turn::{Datagram, Endpoint, Inbound, Path, Relay, Server};

const MIC_RATE: SampleRate = SampleRate::Hz16000;
const REPLY_RATE: SampleRate = SampleRate::Hz24000;
pub(crate) const MAX_FRAME: usize = 960;
const OPUS_FRAME: usize = 480; // 20 ms, mono at the stdio sample rate.
const QUEUE_SAMPLES: usize = REPLY_RATE.hz() as usize * 10;
const MAX_REMOTE_CANDIDATES: usize = 32;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
pub(crate) struct Offer {
    sdp: String,
    ice_servers: Vec<Server>,
}

#[derive(Deserialize, Serialize, Default)]
pub(crate) struct TurnMarkers {
    #[serde(default)]
    false_stop: bool,
    #[serde(default)]
    clipped_start: bool,
}

pub(crate) enum Command {
    Ice(Candidate),
    Begin(String),
    End(String, TurnMarkers),
    Pcm(QueuedPcm),
}

pub(crate) struct QueuedPcm {
    turn: Arc<ActiveTurn>,
    samples: Vec<i16>,
    offset: usize,
    cancellation: Option<Arc<Cancellation>>,
    _capacity: OwnedSemaphorePermit,
}

pub(crate) struct ActiveTurn {
    pub id: String,
    ended: AtomicBool,
}

#[derive(Clone)]
pub(crate) struct Playback {
    pub turn: Arc<ActiveTurn>,
    sender: mpsc::Sender<Command>,
    capacity: Arc<Semaphore>,
}

impl Playback {
    pub fn queue(
        &self,
        samples: &[i16],
        cancellation: Option<&Arc<Cancellation>>,
    ) -> Result<bool, &'static str> {
        if self.turn.ended.load(Ordering::Acquire)
            || cancellation.is_some_and(|token| token.is_cancelled())
        {
            return Err("turn_ended");
        }
        if self.sender.is_closed() {
            return Err("unknown_session");
        }
        let Ok(capacity) = Arc::clone(&self.capacity).try_acquire_many_owned(samples.len() as u32)
        else {
            return Ok(false);
        };
        let Ok(slot) = self.sender.try_reserve() else {
            return Ok(false);
        };
        slot.send(Command::Pcm(QueuedPcm {
            turn: Arc::clone(&self.turn),
            samples: samples.to_vec(),
            offset: 0,
            cancellation: cancellation.cloned(),
            _capacity: capacity,
        }));
        Ok(true)
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Notice<'a> {
    #[serde(rename = "webrtc_answer")]
    Answer { sdp: &'a str },
    #[serde(rename = "webrtc_connected")]
    Connected,
    #[serde(rename = "webrtc_mic_pcm")]
    MicPcm { seq: u64, sample_rate: u32 },
    #[serde(rename = "webrtc_diagnostics")]
    Diagnostics {
        turn_id: &'a str,
        stages_ms: Stages,
        stats: Stats,
        markers: TurnMarkers,
        complete: bool,
    },
    #[serde(rename = "webrtc_closed")]
    Closed { code: &'static str },
    #[serde(rename = "webrtc_rejected")]
    Rejected { code: &'static str },
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Stages {
    started: u64,
    ended: u64,
    first_mic_pcm: Option<u64>,
    first_reply_queued: Option<u64>,
    first_reply_sent: Option<u64>,
}

#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct Stats {
    rtt_ms: Option<f64>,
    jitter_ms: Option<f64>,
    ingress_loss_fraction: Option<f32>,
    egress_loss_fraction: Option<f32>,
    turn_path: Option<Path>,
}

type Emit<'a> = dyn FnMut(Notice<'_>, &[i16]) -> io::Result<()> + Send + 'a;

pub(crate) struct Session<'scope> {
    pub id: String,
    sender: mpsc::Sender<Command>,
    stop: oneshot::Sender<()>,
    turn: Option<Arc<ActiveTurn>>,
    can_play: bool,
    capacity: Arc<Semaphore>,
    worker: ScopedJoinHandle<'scope, ()>,
}

impl<'scope> Session<'scope> {
    pub fn start(
        scope: &'scope Scope<'scope, '_>,
        id: String,
        offer: Offer,
        mut emit: impl FnMut(Notice<'_>, &[i16]) -> io::Result<()> + Send + 'scope,
    ) -> Result<Self> {
        let (sdp, candidates) = parse_offer(&offer.sdp)?;
        let can_play = offer
            .sdp
            .lines()
            .rev()
            .find_map(|line| match line {
                "a=sendrecv" | "a=recvonly" => Some(true),
                "a=sendonly" | "a=inactive" => Some(false),
                _ => None,
            })
            .unwrap_or(true);
        let endpoints = Endpoint::from_servers(&offer.ice_servers)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (sender, commands) = mpsc::channel(512);
        let (stop, stopped) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("jack-voice-webrtc".into())
            .spawn_scoped(scope, move || {
                let result = runtime.block_on(run(
                    sdp, candidates, endpoints, commands, stopped, &mut emit,
                ));
                let code = result.unwrap_or("transport_failed");
                let _ = emit(Notice::Closed { code }, &[]);
                runtime.shutdown_timeout(Duration::ZERO);
            })?;
        Ok(Self {
            id,
            sender,
            stop,
            turn: None,
            can_play,
            capacity: Arc::new(Semaphore::new(QUEUE_SAMPLES)),
            worker,
        })
    }

    pub fn is_finished(&self) -> bool {
        self.worker.is_finished() || self.sender.is_closed()
    }

    pub fn send(&self, command: Command) -> Result<(), &'static str> {
        self.sender.try_send(command).map_err(|_| "transport_busy")
    }

    pub fn begin(&mut self, id: String) -> Result<(), &'static str> {
        if self.turn.is_some() {
            return Err("turn_active");
        }
        self.send(Command::Begin(id.clone()))?;
        self.turn = Some(Arc::new(ActiveTurn {
            id,
            ended: AtomicBool::new(false),
        }));
        Ok(())
    }

    pub fn end(&mut self, id: &str, markers: TurnMarkers) -> Result<(), &'static str> {
        let turn = self
            .turn
            .as_ref()
            .filter(|turn| turn.id == id)
            .ok_or("unknown_turn")?;
        self.send(Command::End(id.to_owned(), markers))?;
        turn.ended.store(true, Ordering::Release);
        self.turn = None;
        Ok(())
    }

    pub fn playback(&self, id: &str) -> Result<Playback, &'static str> {
        if !self.can_play {
            return Err("playback_disabled");
        }
        let turn = self
            .turn
            .as_ref()
            .filter(|turn| turn.id == id)
            .ok_or("unknown_turn")?;
        Ok(Playback {
            turn: Arc::clone(turn),
            sender: self.sender.clone(),
            capacity: Arc::clone(&self.capacity),
        })
    }

    pub fn close(self) {
        if let Some(turn) = self.turn {
            turn.ended.store(true, Ordering::Release);
        }
        let _ = self.stop.send(());
        let _ = self.worker.join();
    }
}

pub(crate) fn parse_candidate(sdp: &str) -> Result<Candidate> {
    let candidate = Candidate::from_sdp_string(sdp)?;
    ensure!(
        candidate.kind() == CandidateKind::Relayed && candidate.proto() == Protocol::Udp,
        "expected a UDP relay candidate"
    );
    Ok(candidate)
}

fn parse_offer(sdp: &str) -> Result<(SdpOffer, HashSet<SocketAddr>)> {
    let mut media = sdp.lines().filter(|line| line.starts_with("m="));
    ensure!(
        media
            .next()
            .is_some_and(|line| line.starts_with("m=audio "))
            && media.next().is_none(),
        "expected one audio media section"
    );
    let mut remote = HashSet::new();
    for line in sdp
        .lines()
        .filter_map(|line| line.strip_prefix("a=candidate:"))
    {
        let candidate = parse_candidate(&format!("candidate:{line}"))?;
        remote.insert(candidate.addr());
        ensure!(remote.len() <= MAX_REMOTE_CANDIDATES, "too many candidates");
    }
    Ok((SdpOffer::from_sdp_string(sdp)?, remote))
}

struct Allocation {
    path: Path,
    sender: mpsc::Sender<Datagram>,
}

struct Turn {
    id: String,
    stages: Stages,
}

struct Media {
    mid: Option<Mid>,
    decoder: OpusDecoder,
    encoder: OpusEncoder,
    pending: VecDeque<QueuedPcm>,
    seq: u64,
    turn: Option<Turn>,
    stats: Stats,
    started: Instant,
}

impl Media {
    fn new(started: Instant) -> Result<Self> {
        let decoder = OpusDecoder::new(MIC_RATE, Channels::Mono)?;
        let mut encoder = OpusEncoder::new(REPLY_RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::BitsPerSecond(
            std::num::NonZeroU32::new(REPLY_RATE.hz()).unwrap(),
        ));
        encoder.set_complexity(5)?;
        Ok(Self {
            mid: None,
            decoder,
            encoder,
            pending: VecDeque::new(),
            seq: 0,
            turn: None,
            stats: Stats::default(),
            started,
        })
    }

    fn elapsed(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn finish_turn(
        &mut self,
        markers: TurnMarkers,
        complete: bool,
        emit: &mut Emit<'_>,
    ) -> io::Result<()> {
        let ended = self.elapsed();
        if let Some(mut turn) = self.turn.take() {
            turn.stages.ended = ended;
            emit(
                Notice::Diagnostics {
                    turn_id: &turn.id,
                    stages_ms: turn.stages,
                    stats: self.stats,
                    markers,
                    complete,
                },
                &[],
            )?;
        }
        self.pending.clear();
        Ok(())
    }

    fn command(
        &mut self,
        command: Command,
        rtc: &mut Rtc,
        remote: &mut HashSet<SocketAddr>,
        emit: &mut Emit<'_>,
    ) -> io::Result<()> {
        let now = self.elapsed();
        let code = match command {
            Command::Ice(candidate) => {
                if remote.len() >= MAX_REMOTE_CANDIDATES && !remote.contains(&candidate.addr()) {
                    "too_many_candidates"
                } else {
                    remote.insert(candidate.addr());
                    rtc.add_remote_candidate(candidate);
                    return Ok(());
                }
            }
            Command::Begin(id) if self.turn.is_none() => {
                self.turn = Some(Turn {
                    id,
                    stages: Stages {
                        started: now,
                        ended: now,
                        first_mic_pcm: None,
                        first_reply_queued: None,
                        first_reply_sent: None,
                    },
                });
                return Ok(());
            }
            Command::End(id, markers) if self.turn.as_ref().is_some_and(|turn| turn.id == id) => {
                return self.finish_turn(markers, true, emit);
            }
            Command::Pcm(pcm) => {
                if let Some(turn) = self.turn.as_mut()
                    && turn.id == pcm.turn.id
                    && !pcm.turn.ended.load(Ordering::Acquire)
                {
                    self.pending.push_back(pcm);
                    turn.stages.first_reply_queued.get_or_insert(now);
                }
                return Ok(());
            }
            Command::Begin(_) => "turn_active",
            Command::End(..) => "unknown_turn",
        };
        emit(Notice::Rejected { code }, &[])
    }

    fn play(&mut self, rtc: &mut Rtc) -> Result<()> {
        if !rtc.is_connected() {
            return Ok(());
        }
        let Some(writer) = self.mid.and_then(|mid| rtc.writer(mid)) else {
            return Ok(());
        };
        let Some(pt) = writer
            .payload_params()
            .find(|p| p.spec().codec == Codec::Opus)
            .map(|p| p.pt())
        else {
            return Ok(());
        };
        let mut pcm = [0; OPUS_FRAME];
        let mut filled = 0;
        while filled < pcm.len() {
            let Some(next) = self.pending.front_mut() else {
                break;
            };
            if next
                .cancellation
                .as_ref()
                .is_some_and(|token| token.is_cancelled())
            {
                self.pending.pop_front();
                continue;
            }
            let count = (next.samples.len() - next.offset).min(pcm.len() - filled);
            pcm[filled..filled + count]
                .copy_from_slice(&next.samples[next.offset..next.offset + count]);
            filled += count;
            next.offset += count;
            if next.offset == next.samples.len() {
                self.pending.pop_front();
            }
        }
        if filled != 0 {
            let mut packet = vec![0; 1275];
            let size = self.encoder.encode_i16(&pcm, OPUS_FRAME, &mut packet)?;
            packet.truncate(size);
            let now = Instant::now();
            writer.write(
                pt,
                now,
                MediaTime::from_micros(self.started.elapsed().as_micros() as u64),
                packet,
            )?;
            let elapsed = self.elapsed();
            if let Some(turn) = self.turn.as_mut() {
                turn.stages.first_reply_sent.get_or_insert(elapsed);
            }
        }
        Ok(())
    }

    fn receive(&mut self, data: &[u8], emit: &mut Emit<'_>) -> io::Result<()> {
        // Opus packets may contain up to 120 ms of decoded PCM.
        const MAX_DECODED_SAMPLES: usize = MIC_RATE.hz() as usize * 120 / 1000;
        let mut pcm = [0; MAX_DECODED_SAMPLES];
        let Ok(samples) = self.decoder.decode_i16(data, MAX_DECODED_SAMPLES, &mut pcm) else {
            return Ok(());
        };
        let now = self.elapsed();
        if let Some(turn) = self.turn.as_mut() {
            turn.stages.first_mic_pcm.get_or_insert(now);
        }
        for frame in pcm[..samples].chunks(MAX_FRAME) {
            emit(
                Notice::MicPcm {
                    seq: self.seq,
                    sample_rate: MIC_RATE.hz(),
                },
                frame,
            )?;
            self.seq += 1;
        }
        Ok(())
    }
}

async fn run(
    sdp: SdpOffer,
    mut remote: HashSet<SocketAddr>,
    endpoints: Vec<Endpoint>,
    mut commands: mpsc::Receiver<Command>,
    mut stopped: oneshot::Receiver<()>,
    emit: &mut Emit<'_>,
) -> Result<&'static str> {
    let start = Instant::now();
    let mut media = Media::new(start)?;
    let mut rtc = Rtc::builder()
        .clear_codecs()
        .enable_opus(true, false)
        .set_stats_interval(Some(Duration::from_millis(250)))
        .build(start);
    let mut gathering = JoinSet::new();
    for endpoint in endpoints {
        gathering.spawn(timeout(Duration::from_secs(3), Relay::allocate(endpoint)));
    }
    let mut relays = Vec::new();
    while !gathering.is_empty() {
        tokio::select! {
            _ = &mut stopped => {
                media.finish_turn(TurnMarkers::default(), false, emit)?;
                return Ok("closed");
            }
            command = commands.recv() => match command {
                Some(command) => media.command(command, &mut rtc, &mut remote, emit)?,
                None => return Ok("closed"),
            },
            result = gathering.join_next() => {
                if let Some(Ok(Ok(Ok(relay)))) = result {
                    relays.push(relay);
                }
            }
        }
    }
    if relays.is_empty() {
        media.finish_turn(TurnMarkers::default(), false, emit)?;
        return Ok("turn_unavailable");
    }
    // str0m gives earlier relay candidates a higher local preference within an address family.
    relays.sort_by_key(|relay| relay.path);
    let (inbound, mut packets) = mpsc::channel(256);
    let mut allocations = HashMap::new();
    let mut tasks = Vec::new();
    for relay in relays {
        let candidate = Candidate::relayed(relay.address, relay.base, Protocol::Udp)?;
        if rtc.add_local_candidate(candidate).is_none() {
            continue;
        }
        let (address, path) = (relay.address, relay.path);
        let (sender, task) = relay.start(inbound.clone());
        allocations.insert(address, Allocation { path, sender });
        tasks.push(task);
    }
    drop(inbound);
    let Ok(answer) = rtc.sdp_api().accept_offer(sdp) else {
        media.finish_turn(TurnMarkers::default(), false, emit)?;
        return Ok("negotiation_failed");
    };
    let sdp = answer.to_sdp_string();
    if !sdp.lines().any(|line| {
        line.starts_with("a=rtpmap:") && line.to_ascii_lowercase().contains(" opus/48000/2")
    }) {
        media.finish_turn(TurnMarkers::default(), false, emit)?;
        return Ok("opus_required");
    }
    emit(Notice::Answer { sdp: &sdp }, &[])?;
    let outcome = drive(
        &mut rtc,
        &mut media,
        &mut allocations,
        &mut remote,
        &mut commands,
        &mut packets,
        emit,
    );
    let outcome = tokio::select! {
        _ = &mut stopped => Ok("closed"),
        result = outcome => result,
    };
    media.finish_turn(TurnMarkers::default(), false, emit)?;
    if rtc.close().is_ok() {
        while let Ok(output) = rtc.poll_output() {
            match output {
                Output::Transmit(packet) => relay_packet(packet, &allocations, &remote),
                Output::Event(_) => {}
                Output::Timeout(_) => break,
            }
        }
    }
    drop(allocations);
    drop(packets);
    for task in tasks {
        let _ = timeout(Duration::from_secs(2), task).await;
    }
    outcome
}

async fn drive(
    rtc: &mut Rtc,
    media: &mut Media,
    allocations: &mut HashMap<SocketAddr, Allocation>,
    remote: &mut HashSet<SocketAddr>,
    commands: &mut mpsc::Receiver<Command>,
    packets: &mut mpsc::Receiver<Inbound>,
    emit: &mut Emit<'_>,
) -> Result<&'static str> {
    let mut playback = interval(Duration::from_millis(20));
    playback.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut connection_deadline = Some(Instant::now() + CONNECT_TIMEOUT);
    loop {
        let deadline = loop {
            match rtc.poll_output()? {
                Output::Timeout(deadline) => break deadline,
                Output::Transmit(packet) => relay_packet(packet, allocations, remote),
                Output::Event(event) => match event {
                    Event::Connected => {
                        connection_deadline = None;
                        emit(Notice::Connected, &[])?;
                    }
                    Event::Closed => return Ok("peer_closed"),
                    Event::IceConnectionStateChange(state) if state.is_disconnected() => {
                        connection_deadline = Some(Instant::now() + CONNECT_TIMEOUT);
                    }
                    Event::IceConnectionStateChange(_) if rtc.is_connected() => {
                        connection_deadline = None;
                    }
                    Event::MediaAdded(added) => media.mid = Some(added.mid),
                    Event::MediaData(data) if data.params.spec().codec == Codec::Opus => {
                        media.receive(&data.data, emit)?;
                    }
                    Event::PeerStats(stats) => {
                        let pair = stats.selected_candidate_pair;
                        let rtt = pair
                            .as_ref()
                            .and_then(|p| p.current_round_trip_time)
                            .or(stats.rtt);
                        media.stats.rtt_ms = rtt.map(|rtt| rtt.as_secs_f64() * 1000.0);
                        media.stats.ingress_loss_fraction = stats.ingress_loss_fraction;
                        media.stats.egress_loss_fraction = stats.egress_loss_fraction;
                        media.stats.turn_path = pair
                            .and_then(|p| allocations.get(&p.local.addr))
                            .map(|r| r.path);
                    }
                    Event::MediaIngressStats(stats) => {
                        media.stats.jitter_ms = Some(f64::from(stats.jitter) / 48.0);
                    }
                    _ => {}
                },
            }
        };
        let wake = connection_deadline.map_or(deadline, |expires| expires.min(deadline));
        tokio::select! {
            packet = packets.recv() => match packet {
                Some(Inbound::Packet(local, packet)) if remote.contains(&packet.peer) => {
                    if let Ok(packet) = Receive::new(Protocol::Udp, packet.peer, local, &packet.data) {
                        rtc.handle_input(Input::Receive(Instant::now(), packet))?;
                    }
                }
                Some(Inbound::Closed(address)) => {
                    allocations.remove(&address);
                    if allocations.is_empty() {
                        return Ok("turn_unavailable");
                    }
                }
                Some(Inbound::Packet(..)) => {}
                None => return Ok("turn_unavailable"),
            },
            command = commands.recv() => match command {
                None => return Ok("closed"),
                Some(command) => media.command(command, rtc, remote, emit)?,
            },
            _ = playback.tick() => media.play(rtc)?,
            () = sleep_until(wake.into()) => {
                let now = Instant::now();
                if connection_deadline.is_some_and(|expires| expires <= now) {
                    return Ok("connection_timeout");
                }
                rtc.handle_input(Input::Timeout(now))?;
            }
        }
    }
}

fn relay_packet(
    packet: str0m::net::Transmit,
    allocations: &HashMap<SocketAddr, Allocation>,
    remote: &HashSet<SocketAddr>,
) {
    if let Some(relay) = allocations.get(&packet.source)
        && remote.contains(&packet.destination)
    {
        let _ = relay.sender.try_send(Datagram {
            peer: packet.destination,
            data: packet.contents.into(),
        });
    }
}
