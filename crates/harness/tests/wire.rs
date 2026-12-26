//! `harness/graded/wire.rs` by itself: what an answer that took over its own
//! program could still try. What the graders do with it is in the other tests.

#[path = "../../../harness/graded/wire.rs"]
mod wire;

#[test]
fn a_reply_says_how_long_it_is_and_has_a_limit() {
    let reply = |said: usize, len: usize| {
        let bytes = [&said.to_le_bytes()[..], &vec![7; len]].concat();
        wire::receive(&mut &*bytes).map(|b| b.len())
    };
    assert_eq!(reply(3, 3), Some(3));
    assert_eq!(reply(3, 9), Some(3));
    assert_eq!(reply(9, 3), None);
    assert_eq!(reply(64 << 20, 64 << 20), Some(64 << 20));
    assert_eq!(reply((64 << 20) + 1, (64 << 20) + 1), None);
}

#[test]
fn a_value_that_ends_early_is_none() {
    let bytes = wire::pack((7u8, vec!["a".to_string()], Some(2.5f64), Err::<bool, _>(())));
    type Whole = (u8, Vec<String>, Option<f64>, Result<bool, ()>);
    let whole = (7, vec!["a".to_string()], Some(2.5), Err(()));
    assert_eq!(wire::unpack::<Whole>(&bytes), Some(whole));
    for end in 0..bytes.len() {
        assert_eq!(wire::unpack::<Whole>(&bytes[..end]), None, "{end}");
    }
    // A count nothing follows makes no room for so many.
    assert_eq!(wire::unpack::<Vec<u64>>(&usize::MAX.to_le_bytes()), None);
    assert_eq!(wire::unpack::<Vec<u8>>(&usize::MAX.to_le_bytes()), None);
    assert_eq!(wire::unpack::<String>(&wire::pack(vec![0xffu8])), None);
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[test]
fn a_locked_thread_reaches_nothing() {
    // The lock holds for the thread that asked, and for what it starts.
    let locked = std::thread::spawn(|| {
        wire::sandbox().unwrap();
        let refused = |r: std::io::Result<()>| r.unwrap_err().raw_os_error() == Some(1);
        let tries = [
            refused(std::fs::read("/etc/hostname").map(drop)),
            refused(std::net::UdpSocket::bind("127.0.0.1:0").map(drop)),
            std::thread::spawn(move || refused(std::fs::read_dir("/").map(drop)))
                .join()
                .unwrap(),
        ];
        (tries, other_cpu_call())
    });
    let (tries, other) = locked.join().unwrap();
    assert_eq!(tries, [true; 3]);
    assert_eq!(
        other, -1,
        "a call numbered for another processor got through"
    );
    assert!(
        std::fs::read("/proc/self/status").is_ok(),
        "only that thread"
    );
}

/// The 32-bit call 20, which asks for the process id. As a 64-bit number it
/// is `writev`, which the lock allows. -1 is "not permitted".
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn other_cpu_call() -> i32 {
    let mut call = 20i32;
    unsafe { std::arch::asm!("int 0x80", inout("eax") call) };
    call
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn other_cpu_call() -> i32 {
    -1 // no such call to make from here
}
