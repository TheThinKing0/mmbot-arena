//! Numbers of a thread's own that are read in inner loops.
//!
//! Built for Windows with the GNU toolchain, every read of a `thread_local!` takes about 25 ns: three locked instructions
//! and two calls into system libraries (`std::sys::thread_local::guard::windows::enable`). The rule switches, read for
//! every weapon of every planned volley, cost a quarter of Council's move time that way. `thread_number!` keeps such a
//! number in a thread slot of the operating system. It reads and writes like a `Cell` in a `thread_local!`, has the same
//! first value in every new thread, and leaves nothing to free when a thread ends. On other systems it is such a `Cell`.

/// A value that fits a thread slot.
pub trait Number: Copy {
    fn bits(self) -> u64;
    fn of(bits: u64) -> Self;
}
impl Number for bool {
    #[inline(always)]
    fn bits(self) -> u64 { u64::from(self) }
    #[inline(always)]
    fn of(bits: u64) -> Self { bits != 0 }
}
macro_rules! number { ($($t:ty),*) => { $(impl Number for $t {
    #[inline(always)]
    fn bits(self) -> u64 { self as u64 }
    #[inline(always)]
    fn of(bits: u64) -> Self { bits as $t }
})* } }
number!(u8, u16, u32, u64);

#[cfg(windows)]
mod slot {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    const _: () = assert!(std::mem::size_of::<usize>() == 8);
    #[link(name = "kernel32")]
    extern "system" {
        fn TlsAlloc() -> u32;
        fn TlsFree(index: u32) -> i32;
        fn TlsGetValue(index: u32) -> *mut c_void;
        fn TlsSetValue(index: u32, value: *mut c_void) -> i32;
    }
    /// A slot's value, by `TlsGetValue`. With the cargo feature `slot_in_place`, which released programs do not have, it is
    /// read where it lies: the first 64 slots of a thread are in its environment block, which the gs register points to
    /// (`TlsSlots` at 0x1480 on 64-bit Windows, a layout that has not changed but is not a documented interface). That costs
    /// one instruction and no call into a system library. Both read the same memory; the test compares them.
    #[inline(always)]
    pub(super) fn read(index: u32) -> usize {
        #[cfg(all(target_arch = "x86_64", feature = "slot_in_place"))]
        if index < 64 {
            let value: usize;
            unsafe {
                std::arch::asm!("mov {value}, gs:[{place}]", place = in(reg) 0x1480 + 8 * index as usize, value = lateout(reg) value,
                    options(nostack, readonly, preserves_flags));
            }
            return value;
        }
        unsafe { TlsGetValue(index) as usize }
    }
    #[cfg(test)]
    pub(super) fn read_by_call(index: u32) -> usize {
        unsafe { TlsGetValue(index) as usize }
    }

    /// The slot holds the value xor the first value, so a thread that never wrote reads the first value.
    pub struct ThreadNumber<T> {
        /// The system's slot number plus one; 0 until a thread writes.
        index: AtomicU32,
        first: T,
    }
    impl<T: super::Number> ThreadNumber<T> {
        pub const fn new(first: T) -> Self {
            Self { index: AtomicU32::new(0), first }
        }
        #[inline(always)]
        pub fn get(&'static self) -> T {
            let i = self.index.load(Relaxed);
            if i == 0 {
                return self.first;
            }
            T::of(read(i - 1) as u64 ^ self.first.bits())
        }
        #[cfg(test)]
        pub(super) fn slot(&'static self) -> Option<u32> {
            self.index.load(Relaxed).checked_sub(1)
        }
        #[cold]
        fn claim(&'static self) -> u32 {
            let made = unsafe { TlsAlloc() };
            assert!(made != u32::MAX, "no thread slot left");
            match self.index.compare_exchange(0, made + 1, Relaxed, Relaxed) {
                Ok(_) => made + 1,
                Err(other) => {
                    unsafe { TlsFree(made) };
                    other
                }
            }
        }
        #[inline]
        pub fn set(&'static self, value: T) {
            let mut i = self.index.load(Relaxed);
            if i == 0 {
                i = self.claim();
            }
            let done = unsafe { TlsSetValue(i - 1, (value.bits() ^ self.first.bits()) as usize as *mut c_void) };
            assert!(done != 0, "thread slot not written");
        }
    }
}

#[cfg(not(windows))]
mod slot {
    pub struct ThreadNumber<T: 'static> {
        cell: &'static std::thread::LocalKey<std::cell::Cell<T>>,
    }
    impl<T: super::Number> ThreadNumber<T> {
        pub const fn new(cell: &'static std::thread::LocalKey<std::cell::Cell<T>>) -> Self {
            Self { cell }
        }
        #[inline(always)]
        pub fn get(&'static self) -> T {
            self.cell.with(|c| c.get())
        }
        #[inline]
        pub fn set(&'static self, value: T) {
            self.cell.with(|c| c.set(value))
        }
    }
}

pub use slot::ThreadNumber;

impl<T: Number + 'static> ThreadNumber<T> {
    #[inline]
    pub fn replace(&'static self, value: T) -> T {
        let old = self.get();
        self.set(value);
        old
    }
    /// As `LocalKey::with`, so that a `Cell` in a `thread_local!` can become a `thread_number!` where it is declared.
    #[inline(always)]
    pub fn with<R>(&'static self, f: impl FnOnce(&'static Self) -> R) -> R {
        f(self)
    }
}

/// `thread_number! { static NAME: u32 = 7; }`: a number of each thread's own, 7 until the thread writes it.
#[macro_export]
macro_rules! thread_number {
    ($($(#[$a:meta])* $v:vis static $name:ident: $t:ty = $first:expr;)*) => { $(
        #[cfg(windows)]
        $(#[$a])* $v static $name: $crate::thread_number::ThreadNumber<$t> = $crate::thread_number::ThreadNumber::new($first);
        #[cfg(not(windows))]
        $(#[$a])* $v static $name: $crate::thread_number::ThreadNumber<$t> = {
            thread_local! { static CELL: std::cell::Cell<$t> = const { std::cell::Cell::new($first) }; }
            $crate::thread_number::ThreadNumber::new(&CELL)
        };
    )* };
}

#[cfg(test)]
mod checks {
    thread_number! {
        static MASK: u32 = u32::MAX;
        static WIDE: u64 = u64::MAX;
        static FLAG: bool = false;
    }
    #[test]
    fn each_thread_has_its_own_number_and_starts_at_the_first_value() {
        assert_eq!((MASK.get(), WIDE.get(), FLAG.get()), (u32::MAX, u64::MAX, false));
        MASK.set(5);
        WIDE.set(0);
        FLAG.set(true);
        assert_eq!(MASK.replace(u32::MAX), 5);
        assert_eq!(MASK.with(|m| m.get()), u32::MAX);
        MASK.set(9);
        std::thread::spawn(|| {
            assert_eq!((MASK.get(), WIDE.get(), FLAG.get()), (u32::MAX, u64::MAX, false));
            MASK.set(1);
            WIDE.set(u64::from(u32::MAX));
            assert_eq!((MASK.get(), WIDE.get()), (1, u64::from(u32::MAX)));
        }).join().unwrap();
        assert_eq!((MASK.get(), WIDE.get(), FLAG.get()), (9, 0, true));
    }

    #[cfg(windows)]
    #[test]
    fn a_slot_read_in_place_is_the_slot_the_system_reads() {
        thread_number! { static PLACED: u64 = 0; }
        for value in [1u64, 0x1234_5678_9abc_def0, u64::MAX, 0] {
            PLACED.set(value);
            let index = PLACED.slot().unwrap();
            assert_eq!(super::slot::read(index), super::slot::read_by_call(index));
            assert_eq!(PLACED.get(), value);
            std::thread::spawn(move || {
                assert_eq!(super::slot::read(index), 0);
                PLACED.set(!value);
                assert_eq!(super::slot::read(index), super::slot::read_by_call(index));
            }).join().unwrap();
        }
    }
}
