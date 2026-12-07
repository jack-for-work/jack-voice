use super::*;

fn rtc() -> Rtc {
    Rtc::builder()
        .clear_codecs()
        .enable_opus(true, false)
        .build(Instant::now())
}

#[test]
fn filters_ice_candidates_to_udp_relay_only() {
    assert_eq!(
        parse_candidate("candidate:1 1 udp 1677734911 2001:db8::1 5000 typ relay")
            .unwrap()
            .addr(),
        "[2001:db8::1]:5000".parse::<SocketAddr>().unwrap()
    );
    for candidate in [
        "",
        "candidate:1 1 udp 2130706431 192.0.2.1 1234 typ host",
        "candidate:1 1 udp 1694498815 192.0.2.1 1234 typ srflx raddr 192.0.2.2 rport 1234",
        "candidate:1 1 udp 1694498815 192.0.2.1 1234 typ prflx raddr 192.0.2.2 rport 1234",
        "candidate:1 1 tcp 1694498815 192.0.2.1 1234 typ relay tcptype passive",
    ] {
        assert!(parse_candidate(candidate).is_err(), "{candidate}");
    }
}

#[test]
fn limits_distinct_candidates_and_rejects_unmatched_turn_commands() {
    let mut rtc = rtc();
    let mut media = Media::new(Instant::now()).unwrap();
    let mut remote = HashSet::new();
    let mut rejections = Vec::new();
    let mut emit = |notice: Notice<'_>, _: &[i16]| {
        if let Notice::Rejected { code } = notice {
            rejections.push(code);
        }
        Ok(())
    };
    let mut send = |command| {
        media
            .command(command, &mut rtc, &mut remote, &mut emit)
            .unwrap()
    };
    let ice = |port| {
        Command::Ice(
            parse_candidate(&format!(
                "candidate:1 1 udp 1677734911 192.0.2.1 {port} typ relay"
            ))
            .unwrap(),
        )
    };
    for port in 5000..5000 + MAX_REMOTE_CANDIDATES {
        send(ice(port));
    }
    send(ice(5000));
    send(ice(6000));
    send(Command::Begin("turn".into()));
    send(Command::Begin("duplicate".into()));
    send(Command::End("other".into(), TurnMarkers::default()));
    send(Command::End("turn".into(), TurnMarkers::default()));
    assert_eq!(
        rejections,
        ["too_many_candidates", "turn_active", "unknown_turn"]
    );
    assert_eq!(remote.len(), MAX_REMOTE_CANDIDATES);
}

#[test]
fn rtp_clock_advances_by_samples_and_resyncs_only_after_idle() {
    let start = Instant::now();
    let mut media = Media::new(start).unwrap();
    assert_eq!(
        media.reply_time(start + Duration::from_millis(30)).numer(),
        1440
    );
    assert_eq!(
        media.reply_time(start + Duration::from_millis(55)).numer(),
        2400
    );
    assert_eq!(
        media.reply_time(start + Duration::from_millis(100)).numer(),
        3360
    );
    media.reply_idle = true;
    assert_eq!(
        media.reply_time(start + Duration::from_millis(500)).numer(),
        24_000
    );
    assert_eq!(
        media.reply_time(start + Duration::from_millis(518)).numer(),
        24_960
    );
}

#[test]
fn counts_sequence_gaps_and_conceals_up_to_120_ms_of_audio() {
    let mut media = Media::new(Instant::now()).unwrap();
    let mut packet = [0; 1275];
    let size = media
        .encoder
        .encode_i16(&[500; OPUS_FRAME], OPUS_FRAME, &mut packet)
        .unwrap();
    let mut frames = Vec::new();
    let mut emit = |notice: Notice<'_>, pcm: &[i16]| {
        if let Notice::MicPcm { seq, .. } = notice {
            frames.push((seq, pcm.len()));
        }
        Ok(())
    };
    // The sequence number is already extended across 16-bit RTP rollover.
    for seq in [65_535, 65_538, 65_537, 65_548] {
        media
            .receive(seq.into(), seq.into(), &packet[..size], &mut emit)
            .unwrap();
    }
    assert_eq!(media.stats.mic_packets_lost, 11);
    assert_eq!(frames, (0..11).map(|seq| (seq, 320)).collect::<Vec<_>>());
}

#[test]
fn synthesis_waits_for_playback_capacity_and_unblocks_when_the_turn_ends() {
    for end_turn in [false, true] {
        thread::scope(|scope| {
            let (mut session, mut commands) = Session::for_test(scope, true, 4);
            session.begin("turn".into()).unwrap();
            let playback = session.playback("turn").unwrap();
            let permit = Arc::clone(&playback.capacity)
                .try_acquire_many_owned(QUEUE_SAMPLES as u32)
                .unwrap();
            let (result, completed) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let token = Arc::new(Cancellation::default());
                result
                    .send(playback.queue_speech(&[1; OPUS_FRAME], &token))
                    .unwrap();
            });
            assert!(matches!(
                completed.recv_timeout(Duration::from_millis(30)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ));
            if end_turn {
                session.end("turn", TurnMarkers::default()).unwrap();
            } else {
                drop(permit);
            }
            assert_eq!(
                completed.recv_timeout(Duration::from_secs(5)).unwrap(),
                Ok(!end_turn)
            );
            assert!(matches!(commands.try_recv().unwrap(), Command::Begin(_)));
            assert!(match commands.try_recv().unwrap() {
                Command::End(..) => end_turn,
                Command::Pcm(_) => !end_turn,
                _ => false,
            });
            session.close();
        });
    }
}
