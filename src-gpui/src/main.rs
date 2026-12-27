#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static ALLOCATOR: vigie_native::CountingAllocator = vigie_native::CountingAllocator::new();

fn main() -> anyhow::Result<()> {
    ALLOCATOR.register();
    vigie_native::run()
}
