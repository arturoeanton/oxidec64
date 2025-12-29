use pixels::{Pixels, SurfaceTexture};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use winit::dpi::LogicalSize;
use winit::event::{Event, VirtualKeyCode, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::window::WindowBuilder;

// PAL timing: 50 frames per second
const FRAME_DURATION: Duration = Duration::from_micros(20000); // 20ms = 50 FPS

/// Definimos nuestros propios KeyCodes para no ensuciar el núcleo con los de Winit.
/// (Aquí podrías agregar mapeos específicos de C64 más adelante)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputKey {
    Up,
    Down,
    Left,
    Right,
    Fire, // Espacio o botón de Joystick
    Reset,
    Other(u32), // Para el resto de teclas ASCII
}

/// Trait (Interfaz) que el Emulador debe implementar para ser corrido por este sistema de video.
/// Esto completa el desacoplamiento: El video no sabe qué es una C64, solo sabe que hay algo que dibuja.
pub trait EmulatorCore {
    /// Se llama cada vez que hay que dibujar un cuadro.
    /// `frame`: es un slice de bytes mutable donde el emulador debe escribir sus pixeles (RGBA).
    fn draw_frame(&mut self, frame: &mut [u8]);

    /// Se llama cuando ocurre un evento de teclado.
    fn on_key(&mut self, key: VirtualKeyCode, pressed: bool);

    /// Se llama cuando se arrastra un archivo a la ventana (drag & drop).
    fn on_drop_file(&mut self, path: PathBuf);
}

pub struct VideoConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// Función principal que toma el control del Hilo Principal (Main Thread).
/// Recibe la configuración y el núcleo del emulador (que implementa el Trait).
pub fn run_loop<E: EmulatorCore + 'static>(
    config: VideoConfig,
    mut emulator: E,
) -> Result<(), Box<dyn std::error::Error>> {
    // 1. Crear el Event Loop de Winit
    let event_loop = EventLoop::new();

    // 2. Crear la Ventana
    let window = {
        let size = LogicalSize::new(config.width as f64, config.height as f64);
        let scaled_size = LogicalSize::new(
            (config.width as f64) * config.scale,
            (config.height as f64) * config.scale,
        );

        WindowBuilder::new()
            .with_title(config.title)
            .with_inner_size(scaled_size)
            .with_min_inner_size(size)
            .build(&event_loop)?
    };

    // 3. Inicializar el buffer de Pixels
    let mut pixels = {
        let window_size = window.inner_size();
        let surface_texture = SurfaceTexture::new(window_size.width, window_size.height, &window);

        // El buffer lógico tiene el tamaño de la C64, no el de la ventana escalada
        Pixels::new(config.width, config.height, surface_texture)?
    };

    // Frame timing
    let mut last_frame_time = Instant::now();

    // 4. Arrancar el Bucle (Winit toma el control aquí)
    event_loop.run(move |event, _, control_flow| {
        // Wait until next frame is due
        *control_flow = ControlFlow::WaitUntil(last_frame_time + FRAME_DURATION);

        match event {
            // Solicitud de cierre de ventana
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }

            // Redimensionado de ventana
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                if let Err(err) = pixels.resize_surface(size.width, size.height) {
                    log::error!("Fallo al redimensionar buffer de pixeles: {}", err);
                    *control_flow = ControlFlow::Exit;
                }
            }

            // Drag & Drop de archivos PRG
            Event::WindowEvent {
                event: WindowEvent::DroppedFile(path),
                ..
            } => {
                emulator.on_drop_file(path);
            }

            // Teclado
            Event::WindowEvent {
                event: WindowEvent::KeyboardInput { input, .. },
                ..
            } => {
                if let Some(keycode) = input.virtual_keycode {
                    let pressed = input.state == winit::event::ElementState::Pressed;

                    // Pasamos el evento limpio al emulador
                    emulator.on_key(keycode, pressed);

                    // Hack rápido para cerrar con ESC
                    if pressed && keycode == VirtualKeyCode::Escape {
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }

            // Momento de dibujar (RedrawRequested)
            Event::MainEventsCleared => {
                // Pedimos redibujar
                window.request_redraw();
            }

            Event::RedrawRequested(_) => {
                // 1. Le pedimos al emulador que llene el buffer
                let frame_buffer = pixels.frame_mut();
                emulator.draw_frame(frame_buffer);

                // 2. Renderizamos a la pantalla
                if let Err(err) = pixels.render() {
                    log::error!("Fallo renderizado: {}", err);
                    *control_flow = ControlFlow::Exit;
                }

                // 3. Update frame timing
                last_frame_time = Instant::now();
            }

            _ => (),
        }
    });
}
