use std::path::PathBuf;
use std::time::{Duration, Instant};

use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
};

use crate::frontend::{config, input::Input, menu, screenshot, ui, video::Renderer};

mod audio;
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
mod memcard;
mod memory;
mod spu;
mod timers;

const CYCLES_PER_FRAME: u32 = 33868800 / 60;
/// One PSX video frame (60 Hz), independent of the display refresh rate.
const FRAME_TIME: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// 33868800 / 60 cycles per frame, divided by 768 cycles per SPU sample.
const SPU_SAMPLES_PER_FRAME: usize = (CYCLES_PER_FRAME / 768) as usize;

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
    menu: Option<menu::Menu>,
    disc_path: Option<PathBuf>,
    renderer: Option<Renderer>,
    audio: Option<audio::AudioOutput>,
    settings: config::Settings,
    input: Input,
    paused: bool,
    step: bool,
    turbo: bool,
    cycles: u32,
    frames: u64,
    fps_frames: u32,
    accumulator: Duration,
    last_tick: Instant,
    fps_start: Instant,
    last_title: Instant,
    last_card_save: Instant,
    title_dirty: bool,
    started: Instant,
}

impl App {
    fn new(cpu: cpu::Cpu, settings: config::Settings, disc_path: Option<PathBuf>) -> App {
        let audio = audio::AudioOutput::new();
        if let Some(audio) = &audio {
            audio.set_volume(settings.volume);
            audio.set_muted(settings.muted);
        }

        let now = Instant::now();

        App {
            cpu,
            menu: None,
            disc_path,
            renderer: None,
            audio,
            input: Input::new(&settings),
            settings,
            paused: false,
            step: false,
            turbo: false,
            cycles: 0,
            frames: 0,
            fps_frames: 0,
            accumulator: Duration::ZERO,
            last_tick: now,
            fps_start: now,
            last_title: now,
            last_card_save: now,
            title_dirty: true,
            started: now,
        }
    }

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

        let samples = self.cpu.interconnect_mut().spu_take_samples();
        // Fast-forward is silent: pushing 4x the samples would just overflow
        // the output queue and resync.
        if !self.turbo {
            if let Some(audio) = &mut self.audio {
                audio.push(&samples);
            }
        }

        self.frames += 1;
        self.fps_frames += 1;
        if self.frames % 300 == 0 {
            // self.cpu.dump_pc();
        }
        if std::env::var_os("PS1_TIMING").is_some() && self.frames % 120 == 0 {
            let elapsed = self.started.elapsed().as_secs_f64();
            eprintln!(
                "timing frames={} elapsed={:.2} fps={:.2}",
                self.frames,
                elapsed,
                self.frames as f64 / elapsed
            );
        }
    }

    /// Runs however many emulated frames are due at this point in real time.
    /// This keeps the game and the SPU at 60 Hz no matter the monitor refresh
    /// rate, which avoids both fast-forwarded music and dropped audio samples.
    fn tick(&mut self) {
        let now = Instant::now();
        self.accumulator += now.saturating_duration_since(self.last_tick);
        self.last_tick = now;

        // Don't try to catch up more than a few frames after a stall.
        if self.accumulator > Duration::from_millis(250) {
            self.accumulator = Duration::from_millis(250);
        }

        let mut simulated = false;

        if self.paused {
            // Keep the audio device fed while paused so it doesn't underrun.
            let mut due = 0u32;
            while self.accumulator >= FRAME_TIME {
                self.accumulator -= FRAME_TIME;
                due += 1;
            }
            if due > 0 {
                if let Some(audio) = &mut self.audio {
                    let silence = vec![0.0f32; SPU_SAMPLES_PER_FRAME * 2 * due as usize];
                    audio.push(&silence);
                }
            }

            if self.step {
                self.step = false;
                self.run_frame();
                simulated = true;
            }
        } else {
            let speed = if self.turbo { 4u32 } else { 1 };
            while self.accumulator >= FRAME_TIME {
                self.accumulator -= FRAME_TIME;
                for _ in 0..speed {
                    self.run_frame();
                }
                simulated = true;
            }
        }

        self.input.poll();
        self.input.apply(self.cpu.interconnect_mut().joypad_mut());

        // Memory cards are battery-backed SRAM: flush changed sectors
        // periodically rather than on every write.
        if now.saturating_duration_since(self.last_card_save) >= Duration::from_secs(2) {
            self.last_card_save = now;
            self.save_memory_card();
        }

        if simulated {
            self.request_redraw();
        }

        self.update_title(now);
    }

    fn present(&mut self) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };

        let scale = renderer.window.scale_factor() as f32;
        let size = renderer.window.inner_size();

        if let Some(menu) = &mut self.menu {
            menu.update_view(size.width as f32, size.height as f32, scale);
            let height = if menu.bar_visible() {
                menu.bar_height()
            } else {
                0.0
            };
            renderer.set_menu_height(height.round() as u32);
        } else {
            renderer.set_menu_height(0);
        }

        self.cpu.interconnect_mut().gpu_mut().render(renderer);

        if let Some(menu) = &self.menu {
            let mut list = ui::DrawList::new();
            menu.draw(&mut list);
            renderer.draw_ui(&list);
        }

        renderer.present();
    }

    fn request_redraw(&self) {
        if let Some(renderer) = &self.renderer {
            renderer.request_redraw();
        }
    }

    fn update_title(&mut self, now: Instant) {
        if !self.title_dirty
            && now.saturating_duration_since(self.last_title) < Duration::from_millis(400)
        {
            return;
        }
        self.title_dirty = false;
        self.last_title = now;

        let elapsed = now.saturating_duration_since(self.fps_start).as_secs_f32();
        let fps = if elapsed > 0.0 {
            self.fps_frames as f32 / elapsed
        } else {
            0.0
        };
        self.fps_frames = 0;
        self.fps_start = now;

        let Some(renderer) = &self.renderer else {
            return;
        };

        let state = if self.paused {
            " | paused"
        } else if self.turbo {
            " | turbo"
        } else {
            ""
        };
        let mute = if self.settings.muted { " | muted" } else { "" };
        let rebind = match self.input.awaiting {
            Some(index) => format!(
                " | rebind {}: press key, Enter=skip, Esc=cancel",
                config::BUTTON_NAMES[index]
            ),
            None => String::new(),
        };

        renderer.window.set_title(&format!(
            "PSX - {:.1} fps{}{}{}",
            fps, state, mute, rebind
        ));
    }

    fn reset(&mut self) {
        self.cpu.interconnect_mut().reset();
        self.cpu.reset();
        if let Some(audio) = &self.audio {
            audio.reset();
        }

        let now = Instant::now();
        self.cycles = 0;
        self.frames = 0;
        self.fps_frames = 0;
        self.accumulator = Duration::ZERO;
        self.last_tick = now;
        self.fps_start = now;
        self.started = now;
        self.paused = false;
        self.turbo = false;
        self.step = false;
        self.input.clear();
        self.title_dirty = true;
        self.request_redraw();
    }

    fn screenshot(&mut self) {
        let Some((rgb, width, height)) = self.cpu.interconnect_mut().gpu_mut().display_rgb()
        else {
            eprintln!("screenshot: display is disabled");
            return;
        };

        let path = screenshot::next_path();
        match screenshot::save_bmp(&path, &rgb, width, height) {
            Ok(()) => eprintln!("screenshot: saved {}", path.display()),
            Err(e) => eprintln!("screenshot: {e}"),
        }
    }

    fn save_memory_card(&mut self) {
        if let Some(card) = self.cpu.interconnect_mut().joypad_mut().card_mut() {
            if let Err(e) = card.save_if_dirty() {
                eprintln!("memcard: save failed: {e}");
            }
        }
    }

    fn apply_audio(&self) {
        if let Some(audio) = &self.audio {
            audio.set_volume(self.settings.volume);
            audio.set_muted(self.settings.muted);
        }
    }

    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.accumulator = Duration::ZERO;
        self.last_tick = Instant::now();
        self.title_dirty = true;
    }

    fn toggle_mute(&mut self) {
        self.settings.muted = !self.settings.muted;
        self.apply_audio();
        self.settings.save();
        self.title_dirty = true;
    }

    fn adjust_volume(&mut self, delta: f32) {
        self.settings.volume = (self.settings.volume + delta).clamp(0.0, 1.0);
        self.apply_audio();
        self.settings.save();
        self.title_dirty = true;
    }

    fn set_aspect(&mut self, aspect: config::AspectMode) {
        self.settings.aspect = aspect;
        if let Some(renderer) = &mut self.renderer {
            renderer.set_aspect(aspect);
        }
        self.settings.save();
        self.title_dirty = true;
        self.request_redraw();
    }

    fn set_fullscreen(&mut self, fullscreen: bool) {
        self.settings.fullscreen = fullscreen;
        if let Some(renderer) = &self.renderer {
            renderer.set_fullscreen(fullscreen);
            renderer.window.set_cursor_visible(!fullscreen);
        }
        if let Some(menu) = &mut self.menu {
            menu.set_bar_visible(!fullscreen);
        }
        self.settings.save();
        self.title_dirty = true;
        self.request_redraw();
    }

    fn start_rebind(&mut self) {
        self.input.begin_rebind();
        self.title_dirty = true;
    }

    fn reset_settings(&mut self) {
        self.settings = config::Settings::default();
        self.input.clear();
        self.input.awaiting = None;
        self.input.set_deadzone(self.settings.deadzone);
        self.apply_audio();
        if let Some(renderer) = &mut self.renderer {
            renderer.set_aspect(self.settings.aspect);
        }
        self.settings.save();
        self.title_dirty = true;
        self.request_redraw();
    }

    fn sync_menu(&mut self) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        menu.update_state(menu::State {
            paused: self.paused,
            turbo: self.turbo,
            muted: self.settings.muted,
            fullscreen: self.settings.fullscreen,
            aspect: self.settings.aspect,
            volume: self.settings.volume,
            has_disc: self.disc_path.is_some(),
        });
    }

    fn handle_menu(&mut self, command: menu::Command, event_loop: &ActiveEventLoop) {
        match command {
            menu::Command::LoadDisc => self.open_disc(),
            menu::Command::ReloadDisc => self.reload_disc(),
            menu::Command::EjectDisc => self.eject_disc(),
            menu::Command::TogglePause => self.toggle_pause(),
            menu::Command::FrameStep => {
                self.paused = true;
                self.step = true;
                self.accumulator = Duration::ZERO;
                self.last_tick = Instant::now();
                self.title_dirty = true;
            }
            menu::Command::Reset => self.reset(),
            menu::Command::ToggleTurbo => {
                self.turbo = !self.turbo;
                self.title_dirty = true;
            }
            menu::Command::Quit => {
                self.settings.save();
                self.save_memory_card();
                event_loop.exit();
            }
            menu::Command::Aspect(aspect) => self.set_aspect(aspect),
            menu::Command::ToggleFullscreen => self.set_fullscreen(!self.settings.fullscreen),
            menu::Command::Screenshot => self.screenshot(),
            menu::Command::ToggleMute => self.toggle_mute(),
            menu::Command::VolumeUp => self.adjust_volume(0.05),
            menu::Command::VolumeDown => self.adjust_volume(-0.05),
            menu::Command::Rebind => self.start_rebind(),
            menu::Command::ResetSettings => self.reset_settings(),
            menu::Command::Controls => self.show_controls(),
            menu::Command::About => self.show_about(),
        }
    }

    fn open_disc(&mut self) {
        let initial_dir = self
            .disc_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|path| path.to_path_buf());

        let Some(menu) = &self.menu else {
            return;
        };
        let Some(path) = menu.open_disc_dialog(initial_dir.as_deref()) else {
            return;
        };

        self.load_disc(path);
    }

    fn reload_disc(&mut self) {
        if let Some(path) = self.disc_path.clone() {
            self.load_disc(path);
        }
    }

    fn eject_disc(&mut self) {
        self.cpu.interconnect_mut().cdrom_mut().set_disc(None);
        self.disc_path = None;
        self.reset();
    }

    fn load_disc(&mut self, path: PathBuf) {
        match cdrom::Disc::open(&path) {
            Ok(disc) => {
                eprintln!("disc_loaded {}", path.display());
                self.cpu.interconnect_mut().cdrom_mut().set_disc(Some(disc));
                self.disc_path = Some(path);
                self.reset();
            }
            Err(e) => {
                let text = format!("Failed to load {}:\r\n{e}", path.display());
                eprintln!("disc: {text}");
                if let Some(menu) = &self.menu {
                    menu.message("ps1_emu", &text);
                }
            }
        }
    }

    fn show_controls(&self) {
        if let Some(menu) = &self.menu {
            menu.show_controls();
        }
    }

    fn show_about(&self) {
        if let Some(menu) = &self.menu {
            menu.show_about();
        }
    }

    fn handle_key(&mut self, code: KeyCode, pressed: bool, event_loop: &ActiveEventLoop) {
        if self.input.awaiting.is_some() {
            self.input.key_event(code, pressed, &mut self.settings);
            if self.input.awaiting.is_none() {
                self.settings.save();
            }
            self.title_dirty = true;
            return;
        }

        if pressed {
            match code {
                KeyCode::Escape => {
                    self.settings.save();
                    self.save_memory_card();
                    event_loop.exit();
                    return;
                }
                KeyCode::F1 => {
                    self.show_controls();
                    return;
                }
                KeyCode::F2 => {
                    self.start_rebind();
                    return;
                }
                KeyCode::F3 => {
                    self.set_aspect(self.settings.aspect.next());
                    return;
                }
                KeyCode::F4 => {
                    self.open_disc();
                    return;
                }
                KeyCode::F5 => {
                    self.reset();
                    return;
                }
                KeyCode::F10 => {
                    self.paused = true;
                    self.step = true;
                    return;
                }
                KeyCode::F11 => {
                    self.set_fullscreen(!self.settings.fullscreen);
                    return;
                }
                KeyCode::F12 => {
                    self.screenshot();
                    return;
                }
                KeyCode::Tab => {
                    self.turbo = true;
                    return;
                }
                KeyCode::KeyP | KeyCode::Space => {
                    self.toggle_pause();
                    return;
                }
                KeyCode::KeyM => {
                    self.toggle_mute();
                    return;
                }
                KeyCode::Equal => {
                    self.adjust_volume(0.05);
                    return;
                }
                KeyCode::Minus => {
                    self.adjust_volume(-0.05);
                    return;
                }
                _ => {}
            }
        } else if code == KeyCode::Tab {
            self.turbo = false;
            return;
        }

        self.input.key_event(code, pressed, &mut self.settings);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.settings.save();
        self.save_memory_card();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }

        let mut menu = menu::Menu::new();
        menu.set_bar_visible(!self.settings.fullscreen);
        match Renderer::new(event_loop, &self.settings) {
            Ok(renderer) => {
                menu.attach(&renderer.window);
                renderer.window.set_cursor_visible(!self.settings.fullscreen);
                self.menu = Some(menu);
                self.renderer = Some(renderer);
                self.sync_menu();
                self.title_dirty = true;
                self.request_redraw();
            }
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
            WindowEvent::CloseRequested => {
                self.settings.save();
                self.save_memory_card();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &self.renderer {
                    renderer.resize();
                }
                if !self.settings.fullscreen && size.width > 0 && size.height > 0 {
                    self.settings.window_width = size.width;
                    self.settings.window_height = size.height;
                }
            }
            WindowEvent::RedrawRequested => self.present(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return;
                }

                if let PhysicalKey::Code(code) = event.physical_key {
                    let pressed = event.state == ElementState::Pressed;

                    if let Some(menu) = &mut self.menu {
                        match menu.key_event(code, pressed) {
                            menu::KeyOutcome::Ignored => {}
                            menu::KeyOutcome::Consumed => {
                                self.request_redraw();
                                return;
                            }
                            menu::KeyOutcome::Command(command) => {
                                self.handle_menu(command, event_loop);
                                self.request_redraw();
                                return;
                            }
                        }
                    }

                    self.handle_key(code, pressed, event_loop);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(menu) = &mut self.menu {
                    menu.cursor_moved(position.x as f32, position.y as f32);
                    if menu.bar_visible() {
                        self.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if state == ElementState::Pressed {
                    let command = self.menu.as_mut().and_then(|menu| menu.click());
                    if let Some(command) = command {
                        self.handle_menu(command, event_loop);
                    }
                    self.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                if focused {
                    if let Some(renderer) = &self.renderer {
                        renderer.window.set_cursor_visible(!self.settings.fullscreen);
                    }
                } else {
                    self.turbo = false;
                    self.input.clear();
                    self.cpu.interconnect_mut().joypad_mut().reset_buttons();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        self.tick();
        self.sync_menu();

        let control = if self.turbo {
            ControlFlow::Poll
        } else {
            ControlFlow::WaitUntil(Instant::now() + FRAME_TIME.saturating_sub(self.accumulator))
        };
        event_loop.set_control_flow(control);
    }
}

fn main() {
    let settings = config::Settings::load();
    let bios = memory::Bios::new("bios/SCPH1001.BIN").expect("failed_to_load_bios");
    let ram = memory::Ram::new();
    let dma = dma::Dma::new();
    let gpu = gpu::Gpu::new();
    let interrupt_control = interrupts::InterruptControl::new();
    let timers = timers::Timers::new();
    let requested_disc = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("roms/Pepsiman.cue"));
    let (disc, disc_path) = match cdrom::Disc::open(&requested_disc) {
        Ok(d) => {
            eprintln!(
                "disc_loaded {} lba16={:?}",
                requested_disc.display(),
                d.user_data(16)
                    .map(|s| String::from_utf8_lossy(&s[8..40]).trim().to_string())
            );
            (Some(d), Some(requested_disc))
        }
        Err(e) => {
            eprintln!("failed_to_load_disc: {e}");
            (None, None)
        }
    };
    let cdrom = cdrom::CdRom::new(disc);
    let mut joypad = joypad::Joypad::new();
    joypad.set_card(Some(memcard::MemoryCard::open("memcards/slot1.mcr")));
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

    let event_loop = EventLoop::builder()
        .build()
        .expect("failed_to_create_event_loop");
    let mut app = App::new(cpu, settings, disc_path);

    event_loop
        .run_app(&mut app)
        .expect("failed_to_run_event_loop");
}
