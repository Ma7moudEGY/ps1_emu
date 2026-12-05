use std::path::Path;

use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::EventLoop,
    keyboard::{Key, KeyCode, PhysicalKey},
};

use crate::{frontend::video::Renderer, interconnect::Interconnect};

mod cdrom;
mod cop0;
mod cpu;
mod debugger;
mod dma;
mod frontend;
mod gpu;
mod gte;
mod interconnect;
mod interrupts;
mod joypad;
mod mdec;
mod memory;
mod spu;
mod timers;

const CYCLES_PER_FRAME: u32 = 33868800 / 60;

#[macro_export]
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace_enabled() {
            println!($($arg)*);
        }
    };
}

struct App {
    cpu: cpu::Cpu,
    renderer: Option<Renderer>,
    cycles: u32,
    frames: u32,
}

impl App {
    fn run_frame(&mut self) {
        self.cycles = 0;
        let mut instructions = 0u32;

        while self.cycles < CYCLES_PER_FRAME {
            self.cycles = self.cycles.saturating_add(self.cpu.run_next_instruction());
            instructions += 1;

            if instructions > CYCLES_PER_FRAME * 2 {
                eprintln!("frame_took_too_many_instructions: {}", instructions);
                break;
            }
        }

        if let Some(renderer) = &mut self.renderer {
            self.cpu.interconnect_mut().gpu_mut().render(renderer);
            renderer.request_redraw();
        }

        self.frames += 1;
        if self.frames % 300 == 0 {
            self.cpu.dump_pc();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }

        match Renderer::new(event_loop) {
            Ok(renderer) => self.renderer = Some(renderer),
            Err(e) => {
                eprintln!("failed_to_create_renderer: {e}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) => {
                if let Some(renderer) = &self.renderer {
                    renderer.resize();
                }
            }
            WindowEvent::RedrawRequested => self.run_frame(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && event.physical_key == PhysicalKey::Code(KeyCode::Escape)
                {
                    event_loop.exit();
                }

                let bit = match event.physical_key {
                    PhysicalKey::Code(KeyCode::ArrowUp) => Some(4),
                    PhysicalKey::Code(KeyCode::ArrowDown) => Some(6),
                    PhysicalKey::Code(KeyCode::ArrowLeft) => Some(7),
                    PhysicalKey::Code(KeyCode::ArrowRight) => Some(5),
                    PhysicalKey::Code(KeyCode::KeyZ) => Some(14), // Cross
                    PhysicalKey::Code(KeyCode::KeyX) => Some(13), // Circle
                    PhysicalKey::Code(KeyCode::KeyA) => Some(15), // Square
                    PhysicalKey::Code(KeyCode::KeyS) => Some(12), // Triangle
                    PhysicalKey::Code(KeyCode::Enter) => Some(3), // Start
                    PhysicalKey::Code(KeyCode::ShiftRight) => Some(0), // Select
                    PhysicalKey::Code(KeyCode::KeyQ) => Some(10), // L1
                    PhysicalKey::Code(KeyCode::KeyW) => Some(11), // R1
                    _ => None,
                };
                if let Some(bit) = bit {
                    let pressed = event.state == ElementState::Pressed;
                    self.cpu
                        .interconnect_mut()
                        .joypad_mut()
                        .set_button(bit, pressed);
                }
            }
            WindowEvent::Focused(false) => self.cpu.interconnect_mut().joypad_mut().reset_buttons(),
            _ => {}
        }
    }
}

fn main() {
    let bios = memory::Bios::new("bios/SCPH1001.BIN").expect("failed_to_load_bios");
    let ram = memory::Ram::new();
    let dma = dma::Dma::new();
    let gpu = gpu::Gpu::new();
    let interrupt_control = interrupts::InterruptControl::new();
    let timers = timers::Timers::new();
    let disc = match cdrom::Disc::from_cue(Path::new("roms/Pepsiman.cue")) {
        Ok(d) => {
            eprintln!(
                "disc_loaded lba16={:?}",
                d.user_data(16)
                    .map(|s| String::from_utf8_lossy(&s[8..40]).trim().to_string())
            );
            Some(d)
        }
        Err(e) => {
            eprintln!("failed_to_load_disc: {e}");
            None
        }
    };
    let cdrom = cdrom::CdRom::new(disc);
    let joypad = joypad::Joypad::new();
    let spu = spu::Spu::new();
    let inter = interconnect::Interconnect::new(
        bios,
        ram,
        dma,
        gpu,
        interrupt_control,
        timers,
        cdrom,
        joypad,
        spu,
    );
    let cpu = cpu::Cpu::new(inter);

    let event_loop = EventLoop::new().expect("failed_to_create_event_loop");
    let mut app = App {
        cpu,
        renderer: None,
        cycles: 0,
        frames: 0,
    };

    event_loop
        .run_app(&mut app)
        .expect("failed_to_run_event_loop");
}
