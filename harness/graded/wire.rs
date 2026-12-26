//! How hidden tests use an answer that runs in a process of its own. The
//! grader puts this file in both programs: the tests' side has `call`, the
//! answer's side has `serve`. Only values cross, so the answer can return
//! anything it likes and can't say how a test went.
#![allow(dead_code)]

use std::io::{Read, Write};

/// A value that can cross.
pub trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(from: &mut &[u8]) -> Option<Self>;
    fn put_all(all: &[Self], out: &mut Vec<u8>) {
        all.iter().for_each(|x| x.put(out));
    }
    fn take_all(n: usize, from: &mut &[u8]) -> Option<Vec<Self>> {
        // Never makes room for more than arrived.
        (0..n).map(|_| Self::take(from)).collect()
    }
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let (some, rest) = from.split_at_checked(size_of::<$t>())?;
                *from = rest;
                Some(<$t>::from_le_bytes(some.try_into().ok()?))
            }
        }
    )*};
}
numbers!(u16 u32 u64 usize i8 i16 i32 i64 isize f32 f64);

// Every message is bytes in bytes: they cross whole, not one by one.
impl Wire for u8 {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let (first, rest) = from.split_first()?;
        *from = rest;
        Some(*first)
    }
    fn put_all(all: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(all);
    }
    fn take_all(n: usize, from: &mut &[u8]) -> Option<Vec<u8>> {
        let (all, rest) = from.split_at_checked(n)?;
        *from = rest;
        Some(all.to_vec())
    }
}

macro_rules! tuples {
    ($(($($t:ident $i:tt)*))*) => {$(
        impl<$($t: Wire),*> Wire for ($($t,)*) {
            fn put(&self, _out: &mut Vec<u8>) {
                $(self.$i.put(_out);)*
            }
            fn take(_from: &mut &[u8]) -> Option<Self> {
                Some(($($t::take(_from)?,)*))
            }
        }
    )*};
}
tuples!(() (A 0) (A 0 B 1) (A 0 B 1 C 2) (A 0 B 1 C 2 D 3) (A 0 B 1 C 2 D 3 E 4) (A 0 B 1 C 2 D 3 E 4 F 5));

impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(u8::take(from)? != 0)
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        T::put_all(self, out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        T::take_all(usize::take(from)?, from)
    }
}

impl Wire for String {
    fn put(&self, out: &mut Vec<u8>) {
        self.as_bytes().to_vec().put(out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        String::from_utf8(Vec::take(from)?).ok()
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        self.iter().for_each(|x| x.put(out));
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(from)? {
            Some(T::take(from)?)
        } else {
            None
        })
    }
}

impl<T: Wire, E: Wire> Wire for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(x) => x.put(out),
            Err(x) => x.put(out),
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(from)? {
            Ok(T::take(from)?)
        } else {
            Err(E::take(from)?)
        })
    }
}

/// `x` as bytes.
pub fn pack<T: Wire>(x: T) -> Vec<u8> {
    let mut out = Vec::new();
    x.put(&mut out);
    out
}

/// The value that `bytes` hold.
pub fn unpack<T: Wire>(mut bytes: &[u8]) -> Option<T> {
    T::take(&mut bytes)
}

/// More than any call has a reason to say.
const MOST: usize = 64 << 20;

fn send(to: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    to.write_all(&[&bytes.len().to_le_bytes(), bytes].concat())?;
    to.flush()
}

pub fn receive(from: &mut impl Read) -> Option<Vec<u8>> {
    let mut len = [0; size_of::<usize>()];
    from.read_exact(&mut len).ok()?;
    let len = Some(usize::from_le_bytes(len)).filter(|n| *n <= MOST)?;
    let mut bytes = Vec::new();
    from.take(len as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes).filter(|b| b.len() == len)
}

// ---- The tests' side ------------------------------------------------------

use std::cell::RefCell;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Answer(Child, ChildStdin, ChildStdout);

impl Answer {
    fn start() -> Answer {
        let program = std::env::var_os("GRADED_ANSWER").expect("the grader names the answer");
        let unprotected = std::env::var_os("GRADED_UNPROTECTED").map(|_| UNPROTECTED);
        let mut child = Command::new(program)
            .args(unprotected)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the answer starts");
        let (to, from) = (child.stdin.take(), child.stdout.take());
        Answer(child, to.expect("piped"), from.expect("piped"))
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

thread_local! {
    // One for each test, since each runs on a thread of its own.
    static ANSWER: RefCell<Answer> = RefCell::new(Answer::start());
}

/// Has the answer run `name`, and returns what it returned. Panics if the
/// answer did, or ended, or returned something else.
pub fn call<R: Wire>(name: &str, args: impl Wire) -> R {
    let reply = ANSWER.with_borrow_mut(|a| {
        let _ = send(&mut a.1, &pack((name.to_string(), pack(args))));
        receive(&mut a.2)
    });
    let Some(reply) = reply else {
        panic!("{name}: the answer ended")
    };
    let Some(reply) = unpack::<Result<Vec<u8>, String>>(&reply) else {
        panic!("{name}: not a reply")
    };
    let reply = reply.unwrap_or_else(|why| panic!("{name}: the answer panicked: {why}"));
    unpack(&reply).unwrap_or_else(|| panic!("{name}: not what it returns"))
}

// ---- The answer's side ----------------------------------------------------

const UNPROTECTED: &str = "unprotected";

/// Where the calls come from and the replies go, in a program that is locked
/// down. Only `lock` makes one.
pub struct Locked(std::fs::File, std::fs::File);

/// The first thing the answer's program does (graded/main.rs), before
/// anything of the answer's can run. A program that can't be locked down ends
/// here, unless an argument says to go on; the grader, which asks for
/// `constants`, is told which it is.
pub fn lock() -> Locked {
    // What the answer prints goes nowhere, and it finds nothing to read.
    let (from, mut to) = private_pipes();
    let refused = sandbox().err();
    let asked = |what: &str| std::env::args().skip(1).any(|a| a == what);
    if asked("constants") {
        let state = refused
            .as_ref()
            .map_or("protected".into(), |why| format!("{UNPROTECTED}: {why}"));
        writeln!(to, "{state}").expect("the grader reads this");
    }
    if refused.is_some() && !asked(UNPROTECTED) {
        std::process::exit(1);
    }
    Locked(from, to)
}

/// A constant that tests read, for `serve`.
pub fn constant<T: std::fmt::Debug>(name: &str, value: T) -> String {
    format!("{name} {} {value:?}", std::any::type_name::<T>())
}

/// Runs calls until the tests are done. `run(name, arguments)` returns the
/// packed result.
pub fn serve(locked: Locked, constants: &[String], mut run: impl FnMut(&str, &[u8]) -> Vec<u8>) {
    let Locked(mut from, mut to) = locked;
    if std::env::args().any(|a| a == "constants") {
        let _ = writeln!(to, "{}", constants.join("\n"));
        return;
    }
    while let Some(call) = receive(&mut from) {
        let (name, args) = unpack::<(String, Vec<u8>)>(&call).expect("a call");
        let run = std::panic::AssertUnwindSafe(|| run(&name, &args));
        let reply = std::panic::catch_unwind(run).map_err(|why| {
            let text = why.downcast_ref::<String>().map(String::as_str);
            let text = text
                .or(why.downcast_ref::<&str>().copied())
                .unwrap_or_default();
            text.chars().take(500).collect::<String>()
        });
        if send(&mut to, &pack(reply)).is_err() {
            return;
        }
    }
}

/// The arguments of a call.
pub fn args<T: Wire>(bytes: &[u8]) -> T {
    unpack(bytes).expect("the arguments this call takes")
}

#[cfg(unix)]
fn private_pipes() -> (std::fs::File, std::fs::File) {
    use std::os::fd::{AsFd, AsRawFd};
    unsafe extern "C" {
        fn dup2(from: i32, to: i32) -> i32;
    }
    let from = std::io::stdin().as_fd().try_clone_to_owned();
    let to = std::io::stdout().as_fd().try_clone_to_owned();
    let null = std::fs::File::options()
        .read(true)
        .write(true)
        .open("/dev/null")
        .expect("/dev/null");
    let moved = (0..3).all(|fd| unsafe { dup2(null.as_raw_fd(), fd) } == fd);
    assert!(moved, "can't move the pipes");
    (from.expect("stdin").into(), to.expect("stdout").into())
}

#[cfg(windows)]
fn private_pipes() -> (std::fs::File, std::fs::File) {
    use std::os::windows::io::{AsHandle, IntoRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetStdHandle(which: u32, to: RawHandle) -> i32;
    }
    let from = std::io::stdin().as_handle().try_clone_to_owned();
    let to = std::io::stdout().as_handle().try_clone_to_owned();
    let null = std::fs::File::options()
        .read(true)
        .write(true)
        .open("NUL")
        .expect("NUL")
        .into_raw_handle();
    let moved = (10..13).all(|which: i32| unsafe { SetStdHandle(-which as u32, null) } != 0);
    assert!(moved, "can't move the pipes");
    (from.expect("stdin").into(), to.expect("stdout").into())
}

/// From here on the kernel refuses this thread, and all it starts, everything
/// but memory, threads, time and the pipes it has open: no files, programs or
/// network, whatever the answer's code spells. Says why where it can't.
pub fn sandbox() -> Result<(), String> {
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    return linux::sandbox();
    #[cfg(not(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )))]
    Err("only Linux on x86-64 or Arm can lock an answer in".into())
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux {
    // (audit architecture, allowed system calls). In order: read, write,
    // readv, writev, close, lseek, fstat; mmap, mprotect, munmap, mremap, brk,
    // madvise; futex, clone, clone3, set_robust_list, rseq, set_tid_address,
    // exit, exit_group, prctl, sched_yield, sched_getaffinity;
    // rt_sigaction, rt_sigprocmask, rt_sigreturn, sigaltstack, tgkill, getpid,
    // gettid; nanosleep, clock_nanosleep, clock_gettime, getrandom, poll or
    // ppoll.
    #[cfg(target_arch = "x86_64")]
    const ALLOWED: (u32, &[u32]) = (
        0xc000_003e,
        &[
            0, 1, 19, 20, 3, 8, 5, 9, 10, 11, 25, 12, 28, 202, 56, 435, 273, 334, 218, 60, 231,
            157, 24, 204, 13, 14, 15, 131, 234, 39, 186, 35, 230, 228, 318, 7,
        ],
    );
    #[cfg(target_arch = "aarch64")]
    const ALLOWED: (u32, &[u32]) = (
        0xc000_00b7,
        &[
            63, 64, 65, 66, 57, 62, 80, 222, 226, 215, 216, 214, 233, 98, 220, 435, 99, 293, 96,
            93, 94, 167, 124, 123, 134, 135, 139, 132, 131, 172, 178, 101, 115, 113, 278, 73,
        ],
    );

    #[repr(C)]
    struct Step(u16, u8, u8, u32);
    #[repr(C)]
    struct Program(u16, *const Step);

    unsafe extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }

    pub fn sandbox() -> Result<(), String> {
        const LOAD: u16 = 0x20;
        const SAME: u16 = 0x15;
        const RETURN: u16 = 0x06;
        let refuse = || Step(RETURN, 0, 0, 0x0005_0001); // fails with EPERM
        let (arch, calls) = ALLOWED;
        let mut steps = vec![
            Step(LOAD, 0, 0, 4),
            Step(SAME, 1, 0, arch),
            refuse(),
            Step(LOAD, 0, 0, 0),
        ];
        for (i, call) in calls.iter().enumerate() {
            steps.push(Step(SAME, (calls.len() - i) as u8, 0, *call));
        }
        steps.push(refuse());
        steps.push(Step(RETURN, 0, 0, 0x7fff_0000)); // allows
        let program = Program(steps.len() as u16, steps.as_ptr());
        let on = unsafe {
            prctl(38, 1usize, 0usize, 0usize, 0usize) == 0 // no new privileges
                && prctl(22, 2usize, &raw const program, 0usize, 0usize) == 0 // the filter
        };
        if on {
            Ok(())
        } else {
            Err(format!(
                "the kernel refused: {}",
                std::io::Error::last_os_error()
            ))
        }
    }
}
