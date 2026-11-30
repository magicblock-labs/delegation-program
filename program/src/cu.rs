use pinocchio_log::log;

#[cfg(any(target_os = "solana", target_arch = "bpf"))]
use pinocchio::syscalls::sol_remaining_compute_units;

pub struct BenchmarkComputeUnit {
    name: &'static str,
    remaining_at_start: u64,
}

impl BenchmarkComputeUnit {
    pub fn start(name: &'static str) -> BenchmarkComputeUnit {
        log!("BENCHMARK BEGIN: [{}]", name);
        Self {
            name,
            remaining_at_start: Self::remaining_cu(),
        }
    }

    fn remaining_cu() -> u64 {
        #[cfg(any(target_os = "solana", target_arch = "bpf"))]
        {
            unsafe { sol_remaining_compute_units() }
        }
        #[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
        {
            0
        }
    }

    pub fn restart(&mut self, name: &'static str) {
        self.elapsed();
        self.name = name;
        self.remaining_at_start = Self::remaining_cu();
    }

    fn elapsed(&mut self) {
        let consumed = self.remaining_at_start - Self::remaining_cu();
        log!(
            "BENCHMARK END: [{}] consumed {} of {} compute units.",
            self.name,
            consumed,
            self.remaining_at_start
        )
    }
}

impl Drop for BenchmarkComputeUnit {
    fn drop(&mut self) {
        self.elapsed();
    }
}

#[macro_export]
macro_rules! compute {
    ($msg:expr=> $($tt:tt)*) => {
        let _log = $crate::cu::BenchmarkComputeUnit::start($msg);
        $($tt)*
    };
}
