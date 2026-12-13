use task::{DecodeError, Decoder};

#[test]
fn all_splits_of_mixed_width_unicode_decode_identically() {
    let text = "A¢中🦀\0z";
    let bytes = text.as_bytes();
    for split in 0..=bytes.len() {
        let mut decoder = Decoder::new();
        let mut output = String::new();
        decoder.feed(&bytes[..split], |c| output.push(c)).unwrap();
        decoder
            .feed(&[], |_| panic!("empty chunks emit nothing"))
            .unwrap();
        decoder.feed(&bytes[split..], |c| output.push(c)).unwrap();
        decoder.finish().unwrap();
        assert_eq!(output, text);
    }
}

#[test]
fn reports_offending_byte_not_just_start_across_chunks() {
    let mut decoder = Decoder::new();
    let mut output = String::new();
    decoder.feed(&[b'a', 0xF0], |c| output.push(c)).unwrap();
    decoder.feed(&[0x9F, 0xA6], |c| output.push(c)).unwrap();
    assert_eq!(output, "a");
    let error = DecodeError::Invalid { start: 1, at: 4 };
    assert_eq!(decoder.feed(&[b'x', b'z'], |c| output.push(c)), Err(error));
    assert_eq!(output, "a");
    assert_eq!(
        decoder.feed(b"new", |_| panic!("decoder is poisoned")),
        Err(error)
    );
    assert_eq!(decoder.finish(), Err(error));
}

#[test]
fn rejects_impossible_prefixes_immediately() {
    for (lead, continuation) in [(0xE0, 0x80), (0xED, 0xA0), (0xF0, 0x8F), (0xF4, 0x90)] {
        let mut decoder = Decoder::new();
        decoder.feed(&[lead], |_| panic!("incomplete")).unwrap();
        assert_eq!(
            decoder.feed(&[continuation], |_| panic!("impossible prefix")),
            Err(DecodeError::Invalid { start: 0, at: 1 })
        );
    }
    for lead in [0x80, 0xC0, 0xC1, 0xF5, 0xFF] {
        assert_eq!(
            Decoder::new().feed(&[lead], |_| panic!("invalid leading byte")),
            Err(DecodeError::Invalid { start: 0, at: 0 })
        );
    }
}

#[test]
fn finish_is_idempotent_and_keeps_a_truncation_error() {
    let mut decoder = Decoder::new();
    decoder.feed(&[b'?', 0xE2, 0x82], |_| {}).unwrap();
    let error = DecodeError::Incomplete { start: 1 };
    assert_eq!(decoder.finish(), Err(error));
    assert_eq!(
        decoder.feed(&[0xAC], |_| panic!("already failed")),
        Err(error)
    );
    assert_eq!(decoder.finish(), Err(error));

    let mut done = Decoder::new();
    assert_eq!(done.finish(), Ok(()));
    assert_eq!(done.finish(), Ok(()));
    assert_eq!(done.feed(&[], |_| {}), Err(DecodeError::Closed));
}

#[test]
fn boundary_scalars_are_emitted_on_their_last_byte() {
    let mut decoder = Decoder::new();
    let mut output = Vec::new();
    for c in [
        '\0',
        '\u{7f}',
        '\u{80}',
        '\u{7ff}',
        '\u{800}',
        '\u{d7ff}',
        '\u{e000}',
        '\u{ffff}',
        '\u{10000}',
        '\u{10ffff}',
    ] {
        let mut storage = [0; 4];
        let bytes = c.encode_utf8(&mut storage).as_bytes();
        let before = output.len();
        for (i, &byte) in bytes.iter().enumerate() {
            decoder.feed(&[byte], |v| output.push(v)).unwrap();
            assert_eq!(output.len(), before + usize::from(i + 1 == bytes.len()));
        }
        assert_eq!(output.last(), Some(&c));
    }
    decoder.finish().unwrap();
}

#[test]
fn rejected_scalars_restore_the_prior_chunk_prefix_and_exact_retry_offset() {
    use task::FeedError;
    let mut d = Decoder::new();
    d.feed(&[0xf0], |_| unreachable!()).unwrap();
    let body = [0x9f, 0xa6, 0x80, b'A', 0xe2, 0x82, 0xac];
    assert_eq!(
        d.feed_retry(&body, |c| Err(c)),
        Err(FeedError::Rejected {
            consumed: 0,
            error: '🦀'
        })
    );
    let mut delivered = String::new();
    let r = d.feed_retry(&body, |c| {
        if c == 'A' {
            Err("full")
        } else {
            delivered.push(c);
            Ok(())
        }
    });
    assert_eq!(
        r,
        Err(FeedError::Rejected {
            consumed: 3,
            error: "full"
        })
    );
    d.feed(&body[3..], |c| delivered.push(c)).unwrap();
    assert_eq!(delivered, "🦀A€");
    assert_eq!(
        d.feed(&[0xff], |_| unreachable!()),
        Err(DecodeError::Invalid { start: 8, at: 8 })
    );
}

#[test]
fn callback_unwind_keeps_prior_commits_and_can_replace_rejected_suffix() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let mut d = Decoder::new();
    d.feed(&[0xe2], |_| unreachable!()).unwrap();
    let blocked = catch_unwind(AssertUnwindSafe(|| {
        let _ = d.feed_retry(&[0x82, 0xac], |_| -> Result<(), ()> { panic!("stop") });
    }));
    assert!(blocked.is_err());
    let mut out = String::new();
    d.feed(&[0x98, 0x83], |c| out.push(c)).unwrap();
    assert_eq!(out, "☃");
    let blocked = catch_unwind(AssertUnwindSafe(|| {
        let _ = d.feed_retry("a€".as_bytes(), |c| -> Result<(), ()> {
            if c == '€' {
                panic!("stop")
            };
            out.push(c);
            Ok(())
        });
    }));
    assert!(blocked.is_err());
    assert_eq!(out, "☃a");
    assert_eq!(
        d.feed(&[0x80], |_| unreachable!()),
        Err(DecodeError::Invalid { start: 4, at: 4 })
    );
}
