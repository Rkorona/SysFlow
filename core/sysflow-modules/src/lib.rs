//! Concrete feature modules. The mock module is for host-side testing;
//! the CPU module (phase 1) is the first real one and the battery module the first read-only one.

pub mod app;
pub mod battery;
pub mod cpu;
pub mod display;
pub mod mem;
pub mod mock;
pub mod network;
pub mod process;
pub mod storage;
pub mod wakelock;

use sysflow_core::ctx::Ctx;
use sysflow_core::module::Module;

/// All modules compiled into this binary. The mock module is only registered when
/// `SYSFLOW_MOCK=1`, so it never shows up on a real device.
pub fn builtin(ctx: &Ctx) -> Vec<Box<dyn Module>> {
    let mut v: Vec<Box<dyn Module>> = vec![
        Box::new(cpu::CpuModule::with_state_dir(
            ctx.sysfs.clone(),
            ctx.data_dir.join("state"),
        )),
        Box::new(battery::BatteryModule::new(ctx.sysfs.clone())),
        // Step 3: read-only items (brightness, current refresh rate) plus the diagnostics. The
        // state dir holds the two on-disk caches (settings 60 s, display dump 30 s).
        Box::new(
            display::DisplayModule::new(ctx.sysfs.clone())
                .with_state_dir(ctx.data_dir.join("state")),
        ),
        Box::new(wakelock::WakelockModule::new(
            ctx.sysfs.clone(),
            ctx.data_dir.join("state"),
        )),
        Box::new(mem::MemModule::with_state_dir(
            ctx.sysfs.clone(),
            ctx.data_dir.join("state"),
        )),
        Box::new(process::ProcessModule::new(ctx.sysfs.clone())),
        Box::new(app::AppModule::with_state_dir(
            ctx.sysfs.clone(),
            ctx.data_dir.join("state"),
        )),
        // Phase 1 (telemetry): read-only items plus the `interfaces` / `probe` verbs. The state dir
        // holds `network.json`, the history baseline and the last seen link.
        Box::new(network::NetworkModule::with_state_dir(
            ctx.sysfs.clone(),
            ctx.data_dir.join("state"),
        )),
        Box::new({
            let storage = storage::StorageModule::with_state_dir(
                ctx.sysfs.clone(),
                ctx.data_dir.join("state"),
            );
            // Host/test override: lets the storage verbs be exercised against a temp directory,
            // exactly like SYSFLOW_SYSFS_ROOT does for sysfs. Unset on device.
            match std::env::var("SYSFLOW_STORAGE_DATA_PATH") {
                Ok(path) if !path.is_empty() => storage.with_data_path(path),
                _ => storage,
            }
        }),
    ];
    if std::env::var("SYSFLOW_MOCK")
        .map(|s| s == "1")
        .unwrap_or(false)
    {
        v.push(Box::new(mock::MockModule::new(
            ctx.data_dir.join("mock_state.json"),
        )));
    }
    v
}
