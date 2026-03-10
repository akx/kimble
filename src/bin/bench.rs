use kimble::game::{SharedStats, Simulator};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let aggro = [50u8, 50, 50, 50];

    // Single-core benchmark
    {
        let stats = Arc::new(SharedStats::new());
        let mut sim = Simulator::new();
        sim.simulate_batch(10_000, &aggro, &stats); // warmup

        let stats = Arc::new(SharedStats::new());
        let start = Instant::now();
        let n = 1_000_000;
        sim.simulate_batch(n, &aggro, &stats);
        let elapsed = start.elapsed();
        let gps = n as f64 / elapsed.as_secs_f64();
        println!(
            "Single-core: {} games in {:.2?} = {:.0} games/sec ({:.1}M/s)",
            n, elapsed, gps, gps / 1_000_000.0
        );
    }

    // Multi-core benchmark
    {
        let num_threads = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        let stats = Arc::new(SharedStats::new());
        let stop = Arc::new(AtomicBool::new(false));

        for _ in 0..num_threads {
            let stop = Arc::clone(&stop);
            let stats = Arc::clone(&stats);
            thread::spawn(move || {
                let mut sim = Simulator::new();
                while !stop.load(Ordering::Relaxed) {
                    sim.simulate_batch(4000, &aggro, &stats);
                }
            });
        }

        thread::sleep(Duration::from_secs(3));
        stop.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(50));

        let games = stats.games.load(Ordering::Relaxed);
        let gps = games as f64 / 3.0;
        println!(
            "Multi-core ({} threads): {} games in 3s = {:.0} games/sec ({:.1}M/s)",
            num_threads, games, gps, gps / 1_000_000.0
        );
    }
}
