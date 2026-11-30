//! Probador visual de gamepad.
//!
//! Lee `/dev/input/js*` en modo no bloqueante desde el bucle principal de GTK,
//! sin hilos lectores, y dibuja el mando en vivo: sticks, D-pad, botones,
//! bumpers y gatillos. El panel lateral muestra los ejes y botones crudos para
//! comprobar qué reporta realmente el dispositivo.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::cairo::{Context, FontSlant, FontWeight, LineCap, LineJoin, LinearGradient};
use gtk4 as gtk;
use libadwaita as adw;

use crate::ui;

const AXES: usize = 16;
const BUTTONS: usize = 16;
const POLL: Duration = Duration::from_millis(16);

const AXIS_LABELS: [&str; 8] = ["LS·X", "LS·Y", "LT", "RS·X", "RS·Y", "RT", "Pad·X", "Pad·Y"];
const BUTTON_LABELS: [&str; BUTTONS] = [
    "A", "B", "X", "Y", "LB", "RB", "View", "Menu", "Guide", "LS", "RS", "Extra 11", "Extra 12",
    "Extra 13", "Extra 14", "Extra 15",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Xbox,
    SwitchPro,
    Ps3,
    Ps4,
    Ps5,
}

impl Model {
    const LABELS: [&'static str; 5] = ["Xbox", "Switch Pro", "PS3", "PS4", "PS5"];
    #[cfg(test)]
    const ALL: [Model; 5] = [
        Model::Xbox,
        Model::SwitchPro,
        Model::Ps3,
        Model::Ps4,
        Model::Ps5,
    ];

    fn from_index(index: u32) -> Self {
        match index {
            1 => Self::SwitchPro,
            2 => Self::Ps3,
            3 => Self::Ps4,
            4 => Self::Ps5,
            _ => Self::Xbox,
        }
    }
}

const OUTLINE: (f64, f64, f64) = (0.067, 0.075, 0.090);
const SHELL_LIGHT: (f64, f64, f64) = (0.894, 0.902, 0.922);
const SHELL_LIGHT_2: (f64, f64, f64) = (0.804, 0.820, 0.847);
const SHELL_DARK: (f64, f64, f64) = (0.169, 0.184, 0.220);
const SHELL_DARK_2: (f64, f64, f64) = (0.102, 0.114, 0.141);
const SHELL_EDGE: (f64, f64, f64) = (0.239, 0.259, 0.298);
const BUMPER: (f64, f64, f64) = (0.392, 0.424, 0.475);
const TRIGGER: (f64, f64, f64) = (0.200, 0.220, 0.259);
const BUTTON: (f64, f64, f64) = (0.290, 0.314, 0.361);
const WELL_LIGHT: (f64, f64, f64) = (0.690, 0.714, 0.761);
const WELL_DARK: (f64, f64, f64) = (0.110, 0.122, 0.149);
const STICK_RING: (f64, f64, f64) = (0.290, 0.314, 0.361);
const STICK_CAP: (f64, f64, f64) = (0.369, 0.400, 0.459);
const STICK_CAP_2: (f64, f64, f64) = (0.180, 0.196, 0.227);
const TOUCH_DARK: (f64, f64, f64) = (0.122, 0.133, 0.165);
const TOUCH_LIGHT: (f64, f64, f64) = (0.933, 0.941, 0.957);
const TRIM_DARK: (f64, f64, f64) = (0.114, 0.125, 0.153);
const ACTIVE: (f64, f64, f64) = (0.231, 0.510, 0.965);
const ACTIVE_EDGE: (f64, f64, f64) = (0.576, 0.773, 0.992);
const LED: (f64, f64, f64) = (0.220, 0.741, 0.973);
const TEXT: (f64, f64, f64) = (0.925, 0.933, 0.949);
const DIM: (f64, f64, f64) = (0.596, 0.616, 0.651);
const SEAM: (f64, f64, f64) = (0.361, 0.400, 0.459);

const SWITCH_BODY: &str = "M 208,60 Q 280,55 352,60 C 396,63 428,76 442,106 L 464,225 C 469,258 466,294 453,312 C 442,326 422,324 410,305 L 368,236 Q 360,222 344,222 L 216,222 Q 200,222 192,236 L 150,305 C 138,324 118,326 107,312 C 94,294 91,258 96,225 L 118,106 C 132,76 164,63 208,60 Z";
const SWITCH_LB: &str = "M 118,98 C 128,72 162,56 208,55 L 212,72 L 122,106 Z";
const SWITCH_RB: &str = "M 442,98 C 432,72 398,56 352,55 L 348,72 L 438,106 Z";
const SWITCH_DPAD: &str =
    "M 215,160 H 231 V 176 H 247 V 192 H 231 V 208 H 215 V 192 H 199 V 176 H 215 Z";
const SWITCH_SEAM_L: &str = "M 104,176 Q 145,202 184,248";
const SWITCH_SEAM_R: &str = "M 456,176 Q 415,202 376,248";

const XBOX_BODY: &str = "M 216,66 L 234,76 L 326,76 L 344,66 C 382,66 418,78 434,104 L 468,218 C 478,256 472,296 446,314 C 430,324 416,316 396,294 L 360,254 Q 344,238 322,238 L 238,238 Q 216,238 200,254 L 164,294 C 144,316 130,324 114,314 C 88,296 82,256 92,218 L 126,104 C 142,78 178,66 216,66 Z";
const XBOX_LB: &str = "M 122,94 C 138,68 178,56 218,62 L 222,76 L 122,102 Z";
const XBOX_RB: &str = "M 438,94 C 422,68 382,56 342,62 L 338,76 L 438,102 Z";
const XBOX_DPAD: &str =
    "M 215,172 H 229 V 187 H 244 V 201 H 229 V 216 H 215 V 201 H 200 V 187 H 215 Z";

const PS3_BODY: &str = "M 190,80 L 370,80 C 412,80 438,98 446,136 L 468,242 C 474,278 462,312 438,318 C 414,324 396,304 386,274 L 368,224 C 358,238 342,244 326,240 C 314,237 306,228 300,220 L 260,220 C 254,228 246,237 234,240 C 218,244 202,238 192,224 L 174,274 C 164,304 146,324 122,318 C 98,312 86,278 92,242 L 114,136 C 122,98 148,80 190,80 Z";
const PS3_L1: &str = "M 124,78 Q 158,64 190,74 L 190,88 L 122,92 Z";
const PS3_R1: &str = "M 436,78 Q 402,64 370,74 L 370,88 L 438,92 Z";

const PS4_BODY: &str = "M 190,80 L 370,80 C 412,80 440,98 448,136 L 470,244 C 476,280 464,314 438,320 C 412,326 394,306 384,276 L 368,226 C 356,240 340,246 324,242 C 312,238 304,228 298,220 L 262,220 C 256,228 248,238 236,242 C 220,246 204,240 192,226 L 176,276 C 166,306 148,326 122,320 C 96,314 84,280 90,244 L 112,136 C 120,98 148,80 190,80 Z";
const PS4_L1: &str = "M 122,82 Q 156,64 190,74 L 190,88 L 120,94 Z";
const PS4_R1: &str = "M 438,82 Q 404,64 370,74 L 370,88 L 440,94 Z";

const PS5_BODY: &str = "M 198,74 Q 280,68 362,74 C 406,76 436,94 448,134 L 474,248 C 480,284 468,318 444,324 C 424,330 408,310 396,280 L 370,232 Q 358,218 338,218 L 222,218 Q 202,218 190,232 L 164,280 C 152,310 136,330 116,324 C 92,318 80,284 86,248 L 112,134 C 124,94 154,76 198,74 Z";
const PS5_TRIM: &str = "M 212,150 L 348,150 C 364,162 378,184 394,218 L 434,316 C 438,322 441,324 444,324 C 424,330 408,310 396,280 L 370,232 Q 358,218 338,218 L 222,218 Q 202,218 190,232 L 164,280 C 152,310 136,330 116,324 C 119,324 122,322 126,316 L 166,218 C 182,184 196,162 212,150 Z";
const PS5_TOUCH: &str =
    "M 198,74 Q 280,68 362,74 L 348,146 Q 345,152 336,152 H 224 Q 215,152 212,146 Z";
const PS5_L1: &str = "M 120,82 C 142,64 174,62 198,68 L 198,84 L 118,96 Z";
const PS5_R1: &str = "M 440,82 C 418,64 386,62 362,68 L 362,84 L 442,96 Z";

const PS_DPAD_UP: &str = "M 148,108 H 164 V 124 L 156,132 L 148,124 Z";
const PS_DPAD_DOWN: &str = "M 148,172 H 164 V 156 L 156,148 L 148,156 Z";
const PS_DPAD_LEFT: &str = "M 124,132 V 148 H 140 L 148,140 L 140,132 Z";
const PS_DPAD_RIGHT: &str = "M 188,132 V 148 H 172 L 164,140 L 172,132 Z";

#[derive(Clone)]
struct Device {
    path: PathBuf,
    name: String,
}

#[derive(Default)]
struct PadState {
    axes: [i16; AXES],
    buttons: [bool; BUTTONS],
    axis_seen: [bool; AXES],
    button_seen: [bool; BUTTONS],
    events: u64,
    last: String,
}

impl PadState {
    fn apply(&mut self, event: &[u8; 8]) {
        let value = i16::from_le_bytes([event[4], event[5]]);
        let number = event[7] as usize;
        let init = event[6] & 0x80 != 0;
        match event[6] & 0x7f {
            0x01 if number < BUTTONS => {
                self.buttons[number] = value != 0;
                self.button_seen[number] = true;
                self.events += 1;
                self.last = format!(
                    "B{number} ({}) {}",
                    BUTTON_LABELS[number],
                    if value == 0 { "soltado" } else { "pulsado" }
                );
            }
            0x02 if number < AXES => {
                self.axes[number] = value;
                self.axis_seen[number] = true;
                if !init {
                    self.events += 1;
                    self.last = format!(
                        "Eje {number} ({}) = {value}",
                        AXIS_LABELS.get(number).copied().unwrap_or("extra")
                    );
                }
            }
            _ => {}
        }
    }
}

struct JsReader {
    file: fs::File,
    #[allow(dead_code)]
    path: PathBuf,
    name: String,
}

impl JsReader {
    fn open(device: &Device) -> io::Result<Self> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&device.path)?;
        Ok(Self {
            file,
            path: device.path.clone(),
            name: device.name.clone(),
        })
    }

    /// Lee todos los eventos disponibles sin bloquear. Devuelve cuántos procesó.
    fn poll(&mut self, state: &mut PadState) -> io::Result<usize> {
        let mut buffer = [0u8; 8 * 64];
        let mut total = 0;
        loop {
            let count = unsafe {
                libc::read(
                    self.file.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::WouldBlock {
                    return Ok(total);
                }
                return Err(error);
            }
            if count == 0 {
                return Ok(total);
            }
            let bytes = &buffer[..count as usize];
            for event in bytes.as_chunks::<8>().0 {
                state.apply(event);
                total += 1;
            }
            if (count as usize) < buffer.len() {
                return Ok(total);
            }
        }
    }
}

/// Abre el probador visual como ventana independiente de Ajustes.
pub fn open(parent: &gtk::ApplicationWindow) {
    let dialog = adw::Window::builder()
        .title("Probador de mando")
        .transient_for(parent)
        .modal(false)
        .default_width(1020)
        .default_height(720)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new("Probador de mando", "Sticks, botones y gatillos en vivo");
    header.set_title_widget(Some(&title));
    let close = gtk::Button::with_label("Cerrar");
    close.add_css_class("flat");
    header.pack_end(&close);
    toolbar.add_top_bar(&header);

    let state = Rc::new(RefCell::new(PadState::default()));
    let model = Rc::new(Cell::new(Model::Xbox));
    let reader: Rc<RefCell<Option<JsReader>>> = Rc::new(RefCell::new(None));
    let devices: Rc<RefCell<Vec<Device>>> = Rc::new(RefCell::new(Vec::new()));
    let alive = Rc::new(Cell::new(true));

    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);

    let status = ui::pill("buscando", "warn");
    let dropdown = gtk::DropDown::from_strings(&["Buscando mandos…"]);
    dropdown.set_hexpand(true);
    dropdown.set_sensitive(false);
    let model_dropdown = gtk::DropDown::from_strings(&Model::LABELS);
    model_dropdown.set_selected(0);
    model_dropdown.set_size_request(170, -1);
    model_dropdown.set_tooltip_text(Some(
        "Silueta visual del mando (Xbox, Switch, PS3, PS4, PS5). Los eventos siguen siendo los crudos.",
    ));
    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.add_css_class("flat");
    refresh.set_tooltip_text(Some("Volver a buscar mandos en /dev/input/js*"));
    let activity = ui::note("");
    activity.set_hexpand(true);
    activity.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let device_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    device_row.append(&dropdown);
    device_row.append(&model_dropdown);
    device_row.append(&refresh);
    device_row.append(&status);
    content.append(&device_row);
    content.append(&activity);

    let area = gtk::DrawingArea::new();
    area.set_content_width(560);
    area.set_content_height(400);
    area.set_hexpand(true);
    area.set_vexpand(true);
    {
        let draw_state = state.clone();
        let draw_model = model.clone();
        area.set_draw_func(move |_, cr, width, height| {
            draw(cr, width, height, &draw_state.borrow(), draw_model.get());
        });
    }
    {
        let model = model.clone();
        let area = area.clone();
        model_dropdown.connect_selected_notify(move |dropdown| {
            model.set(Model::from_index(dropdown.selected()));
            area.queue_draw();
        });
    }

    let pad_card = ui::card();
    pad_card.set_hexpand(true);
    pad_card.set_valign(gtk::Align::Fill);
    pad_card.append(&area);
    pad_card.append(&ui::note(
        "Mueve los sticks, pulsa los botones y aprieta los gatillos. Cambia la silueta arriba; los valores siguen siendo los crudos del mando.",
    ));

    let side = gtk::Box::new(gtk::Orientation::Vertical, 12);
    side.set_size_request(330, -1);

    let axes_card = ui::card();
    axes_card.add_css_class("compact");
    axes_card.set_valign(gtk::Align::Start);
    axes_card.append(&ui::section("Ejes"));
    let mut axis_bars = Vec::new();
    let mut axis_values = Vec::new();
    for (index, label) in AXIS_LABELS.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Label::new(Some(&format!("{index} · {label}")));
        name.set_width_chars(9);
        name.set_xalign(0.0);
        name.add_css_class("dim-label");
        let bar = gtk::ProgressBar::new();
        bar.set_fraction(0.5);
        bar.set_hexpand(true);
        bar.set_valign(gtk::Align::Center);
        bar.add_css_class("pad-axis");
        let value = gtk::Label::new(Some("—"));
        value.set_width_chars(6);
        value.set_xalign(1.0);
        value.add_css_class("mono");
        row.append(&name);
        row.append(&bar);
        row.append(&value);
        axes_card.append(&row);
        axis_bars.push(bar);
        axis_values.push(value);
    }
    side.append(&axes_card);

    let buttons_card = ui::card();
    buttons_card.add_css_class("compact");
    buttons_card.set_valign(gtk::Align::Start);
    buttons_card.append(&ui::section("Botones"));
    let buttons_grid = gtk::Grid::builder()
        .column_spacing(6)
        .row_spacing(6)
        .build();
    let mut button_pills = Vec::new();
    for (index, name) in BUTTON_LABELS.iter().enumerate() {
        let label = gtk::Label::new(Some(&format!("{index}")));
        label.add_css_class("pad-button");
        label.set_width_chars(3);
        label.set_tooltip_text(Some(&format!(
            "Botón {index} · {name} (mapeo Xbox asumido)"
        )));
        buttons_grid.attach(&label, (index % 8) as i32, (index / 8) as i32, 1, 1);
        button_pills.push(label);
    }
    buttons_card.append(&buttons_grid);
    buttons_card.append(&ui::note(
        "Mapeo Xbox asumido: 0 A · 1 B · 2 X · 3 Y · 4 LB · 5 RB · 6 View · 7 Menu · 8 Guide · 9 LS · 10 RS. La silueta es visual; los números son los crudos.",
    ));
    side.append(&buttons_card);

    let event_card = ui::card();
    event_card.add_css_class("compact");
    event_card.set_valign(gtk::Align::Start);
    event_card.append(&ui::section("Último evento"));
    let last = gtk::Label::new(Some("Sin eventos todavía"));
    last.set_xalign(0.0);
    last.set_wrap(true);
    last.add_css_class("mono");
    event_card.append(&last);
    side.append(&event_card);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    body.append(&pad_card);
    body.append(&side);
    content.append(&body);

    let clamp = adw::Clamp::builder()
        .maximum_size(1100)
        .tightening_threshold(960)
        .child(&content)
        .build();
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    toolbar.set_content(Some(&scrolled));
    dialog.set_content(Some(&toolbar));

    // Selector de dispositivo.
    {
        let devices = devices.clone();
        let reader = reader.clone();
        let state = state.clone();
        let status = status.clone();
        let activity = activity.clone();
        dropdown.connect_selected_notify(move |dropdown| {
            let index = dropdown.selected();
            let devices = devices.borrow();
            let Some(device) = devices.get(index as usize) else {
                return;
            };
            open_device(device, &reader, &state, &status, &activity);
        });
    }

    // Reconexión / redetección manual.
    {
        let devices = devices.clone();
        let reader = reader.clone();
        let state = state.clone();
        let status = status.clone();
        let activity = activity.clone();
        let dropdown = dropdown.clone();
        refresh.connect_clicked(move |_| {
            let found = js_devices();
            *devices.borrow_mut() = found;
            let snapshot = devices.borrow().clone();
            populate(&dropdown, &snapshot);
            if let Some(device) = snapshot.first() {
                open_device(device, &reader, &state, &status, &activity);
            } else {
                *reader.borrow_mut() = None;
                *state.borrow_mut() = PadState::default();
                ui::set_pill(&status, "Sin mando", "hot");
                activity
                    .set_text("No hay mandos en /dev/input/js*. Conecta uno y pulsa actualizar.");
            }
        });
    }

    let initial = js_devices();
    *devices.borrow_mut() = initial;
    let snapshot = devices.borrow().clone();
    populate(&dropdown, &snapshot);
    if let Some(device) = snapshot.first() {
        open_device(device, &reader, &state, &status, &activity);
    } else {
        ui::set_pill(&status, "Sin mando", "hot");
        activity.set_text("No hay mandos en /dev/input/js*. Conecta uno y pulsa actualizar.");
    }

    // Bucle de lectura y refresco, en el hilo principal y sin bloquear.
    {
        let state = state.clone();
        let reader = reader.clone();
        let area = area.clone();
        let activity = activity.clone();
        let status = status.clone();
        let last = last.clone();
        let alive = alive.clone();
        let last_events = Rc::new(Cell::new(u64::MAX));
        let axis_bars = axis_bars;
        let axis_values = axis_values;
        let button_pills = button_pills;
        gtk::glib::timeout_add_local(POLL, move || {
            if !alive.get() {
                return gtk::glib::ControlFlow::Break;
            }
            let mut state = state.borrow_mut();
            let mut reader_slot = reader.borrow_mut();
            if let Some(reader) = reader_slot.as_mut() {
                let name = reader.name.clone();
                match reader.poll(&mut state) {
                    Ok(_) => {
                        if !state.last.is_empty() && state.events != last_events.get() {
                            activity.set_text(&format!("{name} · {} eventos", state.events));
                        }
                    }
                    Err(error) => {
                        *reader_slot = None;
                        ui::set_pill(&status, "Desconectado", "hot");
                        activity.set_text(&format!("El mando dejó de responder: {error}"));
                    }
                }
            }
            let changed = state.events != last_events.get();
            if changed {
                last_events.set(state.events);
                for (index, bar) in axis_bars.iter().enumerate() {
                    if state.axis_seen[index] {
                        let value = state.axes[index];
                        bar.set_fraction((value as f64 + 32768.0) / 65535.0);
                        axis_values[index].set_text(&format!("{value}"));
                    } else {
                        bar.set_fraction(0.5);
                        axis_values[index].set_text("—");
                    }
                }
                for (index, pill) in button_pills.iter().enumerate() {
                    if state.buttons[index] {
                        pill.add_css_class("on");
                    } else {
                        pill.remove_css_class("on");
                    }
                }
                last.set_text(if state.last.is_empty() {
                    "Sin eventos todavía"
                } else {
                    &state.last
                });
                area.queue_draw();
            }
            gtk::glib::ControlFlow::Continue
        });
    }

    {
        let alive = alive.clone();
        let reader = reader.clone();
        dialog.connect_close_request(move |_| {
            alive.set(false);
            *reader.borrow_mut() = None;
            gtk::glib::Propagation::Proceed
        });
    }
    let dialog_for_close = dialog.clone();
    close.connect_clicked(move |_| dialog_for_close.close());

    dialog.present();
}

fn open_device(
    device: &Device,
    reader: &RefCell<Option<JsReader>>,
    state: &RefCell<PadState>,
    status: &gtk::Label,
    activity: &gtk::Label,
) {
    match JsReader::open(device) {
        Ok(opened) => {
            *reader.borrow_mut() = Some(opened);
            *state.borrow_mut() = PadState::default();
            ui::set_pill(status, "Conectado", "ok");
            activity.set_text(&format!("{} · {}", device.name, device.path.display()));
        }
        Err(error) => {
            *reader.borrow_mut() = None;
            ui::set_pill(status, "Sin acceso", "hot");
            activity.set_text(&format!(
                "No se pudo abrir {}: {error}. ¿El usuario está en el grupo input?",
                device.path.display()
            ));
        }
    }
}

fn populate(dropdown: &gtk::DropDown, devices: &[Device]) {
    if devices.is_empty() {
        let model = gtk::StringList::new(&["Sin mandos detectados"]);
        dropdown.set_model(Some(&model));
        dropdown.set_selected(u32::MAX);
        dropdown.set_sensitive(false);
        return;
    }
    let labels = devices
        .iter()
        .map(|device| format!("{} · {}", device.name, device.path.display()))
        .collect::<Vec<_>>();
    let refs = labels.iter().map(String::as_str).collect::<Vec<_>>();
    let model = gtk::StringList::new(&refs);
    dropdown.set_sensitive(true);
    dropdown.set_model(Some(&model));
    dropdown.set_selected(0);
}

fn js_devices() -> Vec<Device> {
    let mut devices = fs::read_dir("/dev/input")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| {
                    let path = entry.path();
                    let name = path.file_name()?.to_str()?;
                    let number = name.strip_prefix("js")?.parse::<u32>().ok()?;
                    Some((number, path))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    devices.sort_by_key(|(number, _)| *number);
    devices
        .into_iter()
        .map(|(_, path)| {
            let name = read_name(&path).unwrap_or_else(|| "Gamepad".to_string());
            Device { path, name }
        })
        .collect()
}

fn read_name(path: &Path) -> Option<String> {
    let file = path.file_name()?.to_str()?;
    let sys = Path::new("/sys/class/input").join(file).join("device/name");
    let name = fs::read_to_string(sys).ok()?;
    let name = name.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn draw(cr: &Context, width: i32, height: i32, state: &PadState, model: Model) {
    let scale = (width as f64 / 560.0).min(height as f64 / 360.0);
    let offset_x = (width as f64 - 560.0 * scale) / 2.0;
    let offset_y = (height as f64 - 360.0 * scale) / 2.0;
    cr.translate(offset_x, offset_y);
    cr.scale(scale, scale);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);

    match model {
        Model::Xbox => draw_xbox(cr, state),
        Model::SwitchPro => draw_switch(cr, state),
        Model::Ps3 => draw_ps3(cr, state),
        Model::Ps4 => draw_ps4(cr, state),
        Model::Ps5 => draw_ps5(cr, state),
    }
}

fn draw_switch(cr: &Context, state: &PadState) {
    draw_trigger(cr, 74.0, trigger_fraction(state.axes[2]), false);
    draw_trigger(cr, 444.0, trigger_fraction(state.axes[5]), true);
    draw_bumper(cr, SWITCH_LB, state.buttons[4]);
    draw_bumper(cr, SWITCH_RB, state.buttons[5]);
    draw_shell(cr, SWITCH_BODY, true);
    stroke_path(cr, SWITCH_SEAM_L, SEAM, 1.3, 0.8);
    stroke_path(cr, SWITCH_SEAM_R, SEAM, 1.3, 0.8);
    rounded_rect(cr, 269.0, 60.0, 22.0, 24.0, 2.0);
    set_color(cr, SEAM, 0.9);
    cr.set_line_width(1.4);
    let _ = cr.stroke();
    circle(cr, 308.0, 135.5, 11.0);
    set_color(cr, SEAM, 0.9);
    cr.set_line_width(1.4);
    let _ = cr.stroke();

    draw_center_circle(cr, 232.0, 102.0, 8.5, state.buttons[6], "-", 8.0);
    draw_center_circle(cr, 328.0, 102.0, 8.5, state.buttons[7], "+", 8.0);
    draw_center_rect(cr, 242.0, 128.0, 15.0, 15.0, 3.0, state.buttons[11]);
    circle(cr, 249.5, 135.5, 3.5);
    set_color(cr, OUTLINE, 1.0);
    let _ = cr.fill();
    draw_center_circle(cr, 308.0, 135.5, 8.0, state.buttons[8], "H", 7.0);

    draw_stick(
        cr,
        172.0,
        128.0,
        30.0,
        23.0,
        17.0,
        true,
        state.axes[0],
        state.axes[1],
        state.buttons[9],
    );
    draw_stick(
        cr,
        336.0,
        184.0,
        30.0,
        23.0,
        17.0,
        true,
        state.axes[3],
        state.axes[4],
        state.buttons[10],
    );
    draw_dpad_cross(
        cr,
        SWITCH_DPAD,
        223.0,
        184.0,
        24.0,
        16.0,
        state.axes[6],
        state.axes[7],
    );
    draw_letter_button(cr, 388.0, 100.0, 14.5, "X", state.buttons[2]);
    draw_letter_button(cr, 360.0, 128.0, 14.5, "Y", state.buttons[3]);
    draw_letter_button(cr, 416.0, 128.0, 14.5, "A", state.buttons[0]);
    draw_letter_button(cr, 388.0, 156.0, 14.5, "B", state.buttons[1]);

    draw_text(cr, "ZL", 95.0, 87.0, 10.0, true, TEXT);
    draw_text(cr, "ZR", 465.0, 87.0, 10.0, true, TEXT);
}

fn draw_xbox(cr: &Context, state: &PadState) {
    draw_trigger(cr, 74.0, trigger_fraction(state.axes[2]), false);
    draw_trigger(cr, 444.0, trigger_fraction(state.axes[5]), true);
    draw_bumper(cr, XBOX_LB, state.buttons[4]);
    draw_bumper(cr, XBOX_RB, state.buttons[5]);
    draw_shell(cr, XBOX_BODY, false);

    draw_center_circle(cr, 280.0, 102.0, 16.0, state.buttons[8], "X", 12.0);
    draw_center_circle(cr, 246.0, 140.0, 8.5, state.buttons[6], "", 0.0);
    draw_view_icon(cr, 246.0, 140.0, state.buttons[6]);
    draw_center_rect(cr, 272.0, 150.0, 16.0, 10.0, 3.0, state.buttons[11]);
    draw_center_circle(cr, 314.0, 140.0, 8.5, state.buttons[7], "", 0.0);
    draw_menu_icon(cr, 314.0, 140.0, state.buttons[7]);

    draw_stick(
        cr,
        176.0,
        136.0,
        30.0,
        23.0,
        17.0,
        false,
        state.axes[0],
        state.axes[1],
        state.buttons[9],
    );
    draw_dpad_cross(
        cr,
        XBOX_DPAD,
        222.0,
        194.0,
        22.0,
        14.0,
        state.axes[6],
        state.axes[7],
    );
    draw_letter_button(cr, 386.0, 108.0, 14.5, "Y", state.buttons[3]);
    draw_letter_button(cr, 358.0, 136.0, 14.5, "X", state.buttons[2]);
    draw_letter_button(cr, 414.0, 136.0, 14.5, "B", state.buttons[1]);
    draw_letter_button(cr, 386.0, 164.0, 14.5, "A", state.buttons[0]);
    draw_stick(
        cr,
        336.0,
        194.0,
        30.0,
        23.0,
        17.0,
        false,
        state.axes[3],
        state.axes[4],
        state.buttons[10],
    );

    draw_text(cr, "LT", 95.0, 87.0, 10.0, true, TEXT);
    draw_text(cr, "RT", 465.0, 87.0, 10.0, true, TEXT);
}

fn draw_ps3(cr: &Context, state: &PadState) {
    draw_trigger(cr, 74.0, trigger_fraction(state.axes[2]), false);
    draw_trigger(cr, 444.0, trigger_fraction(state.axes[5]), true);
    draw_bumper(cr, PS3_L1, state.buttons[4]);
    draw_bumper(cr, PS3_R1, state.buttons[5]);
    draw_shell(cr, PS3_BODY, false);

    draw_center_rect(cr, 234.0, 138.0, 22.0, 10.0, 5.0, state.buttons[6]);
    draw_center_rect(cr, 304.0, 138.0, 22.0, 10.0, 5.0, state.buttons[7]);
    draw_center_circle(cr, 280.0, 176.0, 12.0, state.buttons[8], "PS", 7.5);
    draw_dpad_segments(cr, state.axes[6], state.axes[7]);
    draw_ps_button(cr, 402.0, 112.0, 13.5, PsSymbol::Triangle, state.buttons[3]);
    draw_ps_button(cr, 374.0, 140.0, 13.5, PsSymbol::Square, state.buttons[2]);
    draw_ps_button(cr, 430.0, 140.0, 13.5, PsSymbol::Circle, state.buttons[1]);
    draw_ps_button(cr, 402.0, 168.0, 13.5, PsSymbol::Cross, state.buttons[0]);

    draw_stick(
        cr,
        222.0,
        202.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[0],
        state.axes[1],
        state.buttons[9],
    );
    draw_stick(
        cr,
        338.0,
        202.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[3],
        state.axes[4],
        state.buttons[10],
    );

    draw_text(cr, "L2", 95.0, 87.0, 10.0, true, TEXT);
    draw_text(cr, "R2", 465.0, 87.0, 10.0, true, TEXT);
}

fn draw_ps4(cr: &Context, state: &PadState) {
    draw_trigger(cr, 74.0, trigger_fraction(state.axes[2]), false);
    draw_trigger(cr, 444.0, trigger_fraction(state.axes[5]), true);
    draw_bumper(cr, PS4_L1, state.buttons[4]);
    draw_bumper(cr, PS4_R1, state.buttons[5]);
    draw_shell(cr, PS4_BODY, false);

    rounded_rect(cr, 208.0, 80.0, 144.0, 72.0, 8.0);
    set_color(cr, TOUCH_DARK, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(2.0);
    let _ = cr.stroke();
    draw_line(cr, 224.0, 86.0, 336.0, 86.0, LED, 2.2);

    draw_center_rect(cr, 190.0, 90.0, 10.0, 20.0, 5.0, state.buttons[6]);
    draw_center_rect(cr, 360.0, 90.0, 10.0, 20.0, 5.0, state.buttons[7]);
    draw_center_circle(cr, 280.0, 196.0, 14.0, state.buttons[8], "PS", 7.5);
    draw_dpad_segments(cr, state.axes[6], state.axes[7]);
    draw_ps_button(cr, 404.0, 112.0, 14.0, PsSymbol::Triangle, state.buttons[3]);
    draw_ps_button(cr, 376.0, 140.0, 14.0, PsSymbol::Square, state.buttons[2]);
    draw_ps_button(cr, 432.0, 140.0, 14.0, PsSymbol::Circle, state.buttons[1]);
    draw_ps_button(cr, 404.0, 168.0, 14.0, PsSymbol::Cross, state.buttons[0]);

    draw_stick(
        cr,
        222.0,
        200.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[0],
        state.axes[1],
        state.buttons[9],
    );
    draw_stick(
        cr,
        338.0,
        200.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[3],
        state.axes[4],
        state.buttons[10],
    );

    draw_text(cr, "L2", 95.0, 87.0, 10.0, true, TEXT);
    draw_text(cr, "R2", 465.0, 87.0, 10.0, true, TEXT);
}

fn draw_ps5(cr: &Context, state: &PadState) {
    draw_trigger(cr, 74.0, trigger_fraction(state.axes[2]), false);
    draw_trigger(cr, 444.0, trigger_fraction(state.axes[5]), true);
    draw_bumper(cr, PS5_L1, state.buttons[4]);
    draw_bumper(cr, PS5_R1, state.buttons[5]);
    draw_shell(cr, PS5_BODY, true);

    svg_path(cr, PS5_TRIM);
    set_color(cr, TRIM_DARK, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(2.0);
    let _ = cr.stroke();
    svg_path(cr, PS5_TOUCH);
    set_color(cr, TOUCH_LIGHT, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(2.0);
    let _ = cr.stroke();
    draw_line(cr, 201.0, 80.0, 213.0, 144.0, LED, 2.2);
    draw_line(cr, 359.0, 80.0, 347.0, 144.0, LED, 2.2);

    draw_center_rect(cr, 182.0, 88.0, 9.0, 18.0, 4.5, state.buttons[6]);
    draw_center_rect(cr, 369.0, 88.0, 9.0, 18.0, 4.5, state.buttons[7]);
    draw_center_circle(cr, 280.0, 188.0, 11.5, state.buttons[8], "PS", 7.0);
    draw_center_rect(cr, 271.0, 205.0, 18.0, 5.0, 2.5, state.buttons[11]);
    draw_dpad_segments(cr, state.axes[6], state.axes[7]);
    draw_ps_button(cr, 402.0, 112.0, 13.5, PsSymbol::Triangle, state.buttons[3]);
    draw_ps_button(cr, 374.0, 140.0, 13.5, PsSymbol::Square, state.buttons[2]);
    draw_ps_button(cr, 430.0, 140.0, 13.5, PsSymbol::Circle, state.buttons[1]);
    draw_ps_button(cr, 402.0, 168.0, 13.5, PsSymbol::Cross, state.buttons[0]);

    draw_stick(
        cr,
        222.0,
        190.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[0],
        state.axes[1],
        state.buttons[9],
    );
    draw_stick(
        cr,
        338.0,
        190.0,
        28.0,
        21.0,
        16.0,
        false,
        state.axes[3],
        state.axes[4],
        state.buttons[10],
    );

    draw_text(cr, "L2", 95.0, 87.0, 10.0, true, TEXT);
    draw_text(cr, "R2", 465.0, 87.0, 10.0, true, TEXT);
}

fn draw_shell(cr: &Context, path: &str, light: bool) {
    cr.save().ok();
    cr.translate(0.0, 4.0);
    fill_path(cr, path, (0.0, 0.0, 0.0), 0.32);
    cr.restore().ok();

    svg_path(cr, path);
    let gradient = LinearGradient::new(0.0, 55.0, 0.0, 325.0);
    if light {
        gradient.add_color_stop_rgba(0.0, 0.953, 0.961, 0.973, 1.0);
        gradient.add_color_stop_rgba(0.55, SHELL_LIGHT.0, SHELL_LIGHT.1, SHELL_LIGHT.2, 1.0);
        gradient.add_color_stop_rgba(1.0, SHELL_LIGHT_2.0, SHELL_LIGHT_2.1, SHELL_LIGHT_2.2, 1.0);
    } else {
        gradient.add_color_stop_rgba(0.0, SHELL_EDGE.0, SHELL_EDGE.1, SHELL_EDGE.2, 1.0);
        gradient.add_color_stop_rgba(0.5, SHELL_DARK.0, SHELL_DARK.1, SHELL_DARK.2, 1.0);
        gradient.add_color_stop_rgba(1.0, SHELL_DARK_2.0, SHELL_DARK_2.1, SHELL_DARK_2.2, 1.0);
    }
    let _ = cr.set_source(&gradient);
    let _ = cr.fill_preserve();
    if light {
        set_color(cr, OUTLINE, 1.0);
    } else {
        set_color(cr, SHELL_EDGE, 1.0);
    }
    cr.set_line_width(2.2);
    let _ = cr.stroke();
}

fn trigger_shape(cr: &Context, x: f64, mirrored: bool) {
    if mirrored {
        cr.move_to(x + 2.0, 104.0);
        cr.curve_to(x, 86.0, x + 1.0, 73.0, x + 10.0, 70.0);
        cr.line_to(x + 30.0, 74.0);
        cr.curve_to(x + 38.0, 76.0, x + 40.0, 90.0, x + 38.0, 104.0);
    } else {
        cr.move_to(x + 4.0, 104.0);
        cr.curve_to(x + 2.0, 90.0, x + 4.0, 76.0, x + 12.0, 74.0);
        cr.line_to(x + 32.0, 70.0);
        cr.curve_to(x + 40.0, 73.0, x + 42.0, 86.0, x + 40.0, 104.0);
    }
    cr.close_path();
}

fn draw_trigger(cr: &Context, x: f64, fraction: f64, mirrored: bool) {
    trigger_shape(cr, x, mirrored);
    set_color(cr, TRIGGER, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(1.5);
    let _ = cr.stroke();

    if fraction > 0.0 {
        cr.save().ok();
        trigger_shape(cr, x, mirrored);
        cr.clip();
        set_color(cr, ACTIVE, 0.45 + 0.45 * fraction);
        cr.rectangle(x, 70.0 + 34.0 * (1.0 - fraction), 42.0, 34.0 * fraction);
        let _ = cr.fill();
        cr.restore().ok();
        trigger_shape(cr, x, mirrored);
        set_color(cr, ACTIVE_EDGE, 0.9);
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    }
}

fn draw_bumper(cr: &Context, path: &str, pressed: bool) {
    svg_path(cr, path);
    set_color(cr, if pressed { ACTIVE } else { BUMPER }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
    cr.set_line_width(2.0);
    let _ = cr.stroke();
}

#[allow(clippy::too_many_arguments)]
fn draw_stick(
    cr: &Context,
    x: f64,
    y: f64,
    well: f64,
    ring: f64,
    cap: f64,
    light_well: bool,
    axis_x: i16,
    axis_y: i16,
    clicked: bool,
) {
    circle(cr, x, y, well);
    set_color(cr, if light_well { WELL_LIGHT } else { WELL_DARK }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(1.6);
    let _ = cr.stroke();

    circle(cr, x, y, ring);
    set_color(cr, STICK_RING, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(1.8);
    let _ = cr.stroke();

    let dx = (axis_x as f64 / 32767.0).clamp(-1.0, 1.0) * cap * 0.42;
    let dy = (axis_y as f64 / 32767.0).clamp(-1.0, 1.0) * cap * 0.42;
    circle(cr, x + dx, y + dy + 1.5, cap);
    set_color(cr, (0.0, 0.0, 0.0), 0.35);
    let _ = cr.fill();

    circle(cr, x + dx, y + dy, cap);
    set_color(cr, STICK_CAP, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(1.8);
    let _ = cr.stroke();

    circle(cr, x + dx, y + dy, cap * 0.48);
    set_color(cr, STICK_CAP_2, 1.0);
    let _ = cr.fill();
    set_color(cr, (1.0, 1.0, 1.0), 0.12);
    cr.set_line_width(2.0);
    cr.arc(
        x + dx,
        y + dy,
        cap * 0.48,
        std::f64::consts::PI * 1.1,
        std::f64::consts::PI * 1.6,
    );
    let _ = cr.stroke();

    if clicked {
        circle(cr, x, y, well + 2.0);
        set_color(cr, ACTIVE_EDGE, 0.9);
        cr.set_line_width(2.2);
        let _ = cr.stroke();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_dpad_cross(
    cr: &Context,
    path: &str,
    cx: f64,
    cy: f64,
    half: f64,
    thick: f64,
    axis_x: i16,
    axis_y: i16,
) {
    svg_path(cr, path);
    set_color(cr, BUTTON, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, OUTLINE, 1.0);
    cr.set_line_width(1.8);
    let _ = cr.stroke();

    let (up, down, left, right) = dpad_pressed(axis_x, axis_y);
    let arms = [
        (cx - thick / 2.0, cy - half, thick, half, up),
        (cx - thick / 2.0, cy, thick, half, down),
        (cx - half, cy - thick / 2.0, half, thick, left),
        (cx, cy - thick / 2.0, half, thick, right),
    ];
    for (x, y, width, height, pressed) in arms {
        if pressed {
            rounded_rect(cr, x, y, width, height, 2.0);
            set_color(cr, ACTIVE, 1.0);
            let _ = cr.fill_preserve();
            set_color(cr, ACTIVE_EDGE, 0.9);
            cr.set_line_width(1.2);
            let _ = cr.stroke();
        }
    }
}

fn draw_dpad_segments(cr: &Context, axis_x: i16, axis_y: i16) {
    let (up, down, left, right) = dpad_pressed(axis_x, axis_y);
    for (path, pressed) in [
        (PS_DPAD_UP, up),
        (PS_DPAD_DOWN, down),
        (PS_DPAD_LEFT, left),
        (PS_DPAD_RIGHT, right),
    ] {
        svg_path(cr, path);
        set_color(cr, if pressed { ACTIVE } else { BUTTON }, 1.0);
        let _ = cr.fill_preserve();
        set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
        cr.set_line_width(1.8);
        let _ = cr.stroke();
    }
}

fn draw_letter_button(cr: &Context, x: f64, y: f64, radius: f64, label: &str, pressed: bool) {
    if pressed {
        circle(cr, x, y, radius + 3.0);
        set_color(cr, ACTIVE, 0.22);
        let _ = cr.fill();
    }
    circle(cr, x, y, radius);
    set_color(cr, if pressed { ACTIVE } else { BUTTON }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
    cr.set_line_width(1.8);
    let _ = cr.stroke();
    draw_text(cr, label, x, y + 0.5, 13.0, true, TEXT);
}

#[derive(Clone, Copy)]
enum PsSymbol {
    Triangle,
    Square,
    Circle,
    Cross,
}

fn draw_ps_button(cr: &Context, x: f64, y: f64, radius: f64, symbol: PsSymbol, pressed: bool) {
    if pressed {
        circle(cr, x, y, radius + 3.0);
        set_color(cr, ACTIVE, 0.22);
        let _ = cr.fill();
    }
    circle(cr, x, y, radius);
    set_color(cr, if pressed { ACTIVE } else { BUTTON }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
    cr.set_line_width(1.8);
    let _ = cr.stroke();
    set_color(cr, TEXT, 1.0);
    cr.set_line_width(1.8);
    match symbol {
        PsSymbol::Triangle => {
            cr.move_to(x, y - radius * 0.52);
            cr.line_to(x + radius * 0.48, y + radius * 0.34);
            cr.line_to(x - radius * 0.48, y + radius * 0.34);
            cr.close_path();
            let _ = cr.stroke();
        }
        PsSymbol::Square => {
            rounded_rect(
                cr,
                x - radius * 0.38,
                y - radius * 0.38,
                radius * 0.76,
                radius * 0.76,
                1.0,
            );
            let _ = cr.stroke();
        }
        PsSymbol::Circle => {
            circle(cr, x, y, radius * 0.42);
            let _ = cr.stroke();
        }
        PsSymbol::Cross => {
            cr.move_to(x - radius * 0.4, y - radius * 0.4);
            cr.line_to(x + radius * 0.4, y + radius * 0.4);
            cr.move_to(x - radius * 0.4, y + radius * 0.4);
            cr.line_to(x + radius * 0.4, y - radius * 0.4);
            let _ = cr.stroke();
        }
    }
}

fn draw_center_circle(
    cr: &Context,
    x: f64,
    y: f64,
    radius: f64,
    pressed: bool,
    label: &str,
    font_size: f64,
) {
    circle(cr, x, y, radius);
    set_color(cr, if pressed { ACTIVE } else { BUTTON }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
    cr.set_line_width(1.6);
    let _ = cr.stroke();
    if !label.is_empty() && font_size > 0.0 {
        draw_text(cr, label, x, y + 0.5, font_size, true, TEXT);
    }
}

fn draw_center_rect(
    cr: &Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
    pressed: bool,
) {
    rounded_rect(cr, x, y, width, height, radius);
    set_color(cr, if pressed { ACTIVE } else { BUTTON }, 1.0);
    let _ = cr.fill_preserve();
    set_color(cr, if pressed { ACTIVE_EDGE } else { OUTLINE }, 1.0);
    cr.set_line_width(1.6);
    let _ = cr.stroke();
}

fn draw_view_icon(cr: &Context, x: f64, y: f64, pressed: bool) {
    set_color(cr, if pressed { TEXT } else { DIM }, 1.0);
    cr.set_line_width(1.0);
    rounded_rect(cr, x - 4.0, y - 3.5, 5.0, 4.0, 1.0);
    let _ = cr.stroke();
    rounded_rect(cr, x - 1.0, y - 0.5, 5.0, 4.0, 1.0);
    let _ = cr.stroke();
}

fn draw_menu_icon(cr: &Context, x: f64, y: f64, pressed: bool) {
    set_color(cr, if pressed { TEXT } else { DIM }, 1.0);
    cr.set_line_width(1.0);
    for offset in [-3.0, 0.0, 3.0] {
        cr.move_to(x - 4.0, y + offset);
        cr.line_to(x + 4.0, y + offset);
        let _ = cr.stroke();
    }
}

fn draw_line(cr: &Context, x1: f64, y1: f64, x2: f64, y2: f64, color: (f64, f64, f64), width: f64) {
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
    set_color(cr, color, 1.0);
    cr.set_line_width(width);
    let _ = cr.stroke();
}

fn draw_text(
    cr: &Context,
    text: &str,
    x: f64,
    y: f64,
    size: f64,
    bold: bool,
    color: (f64, f64, f64),
) {
    if size <= 0.0 {
        return;
    }
    set_color(cr, color, 1.0);
    cr.select_font_face(
        "Sans",
        FontSlant::Normal,
        if bold {
            FontWeight::Bold
        } else {
            FontWeight::Normal
        },
    );
    cr.set_font_size(size);
    centered(cr, text, x, y);
}

fn dpad_pressed(axis_x: i16, axis_y: i16) -> (bool, bool, bool, bool) {
    let horizontal = axis_x.unsigned_abs() > 16000;
    let vertical = axis_y.unsigned_abs() > 16000;
    (
        vertical && axis_y < 0,
        vertical && axis_y > 0,
        horizontal && axis_x < 0,
        horizontal && axis_x > 0,
    )
}

fn trigger_fraction(value: i16) -> f64 {
    (value.max(0) as f64 / 32767.0).clamp(0.0, 1.0)
}

fn svg_path(cr: &Context, data: &str) {
    cr.new_path();
    let tokens = path_tokens(data);
    let mut index = 0usize;
    let mut command = 'M';
    let mut current_x = 0.0;
    let mut current_y = 0.0;
    let mut start_x = 0.0;
    let mut start_y = 0.0;
    let mut relative = false;

    while index < tokens.len() {
        let token = &tokens[index];
        if token.len() == 1 && token.as_bytes()[0].is_ascii_alphabetic() {
            let ch = token.as_bytes()[0] as char;
            command = ch;
            relative = ch.is_ascii_lowercase();
            index += 1;
            if ch.eq_ignore_ascii_case(&'Z') {
                cr.close_path();
                current_x = start_x;
                current_y = start_y;
                continue;
            }
        }
        let base_x = if relative { current_x } else { 0.0 };
        let base_y = if relative { current_y } else { 0.0 };
        match command.to_ascii_uppercase() {
            'M' => {
                let x = base_x + read_number(&tokens, &mut index);
                let y = base_y + read_number(&tokens, &mut index);
                cr.move_to(x, y);
                current_x = x;
                current_y = y;
                start_x = x;
                start_y = y;
                command = if relative { 'l' } else { 'L' };
            }
            'L' => {
                let x = base_x + read_number(&tokens, &mut index);
                let y = base_y + read_number(&tokens, &mut index);
                cr.line_to(x, y);
                current_x = x;
                current_y = y;
            }
            'H' => {
                let x = base_x + read_number(&tokens, &mut index);
                cr.line_to(x, current_y);
                current_x = x;
            }
            'V' => {
                let y = base_y + read_number(&tokens, &mut index);
                cr.line_to(current_x, y);
                current_y = y;
            }
            'C' => {
                let x1 = base_x + read_number(&tokens, &mut index);
                let y1 = base_y + read_number(&tokens, &mut index);
                let x2 = base_x + read_number(&tokens, &mut index);
                let y2 = base_y + read_number(&tokens, &mut index);
                let x = base_x + read_number(&tokens, &mut index);
                let y = base_y + read_number(&tokens, &mut index);
                cr.curve_to(x1, y1, x2, y2, x, y);
                current_x = x;
                current_y = y;
            }
            'Q' => {
                let qx = base_x + read_number(&tokens, &mut index);
                let qy = base_y + read_number(&tokens, &mut index);
                let x = base_x + read_number(&tokens, &mut index);
                let y = base_y + read_number(&tokens, &mut index);
                let c1x = current_x + 2.0 / 3.0 * (qx - current_x);
                let c1y = current_y + 2.0 / 3.0 * (qy - current_y);
                let c2x = x + 2.0 / 3.0 * (qx - x);
                let c2y = y + 2.0 / 3.0 * (qy - y);
                cr.curve_to(c1x, c1y, c2x, c2y, x, y);
                current_x = x;
                current_y = y;
            }
            _ => break,
        }
    }
}

fn path_tokens(data: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in data.chars() {
        if ch.is_ascii_alphabetic() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(ch.to_string());
        } else if ch.is_whitespace() || ch == ',' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn read_number(tokens: &[String], index: &mut usize) -> f64 {
    let value = tokens
        .get(*index)
        .and_then(|token| token.parse::<f64>().ok())
        .unwrap_or(0.0);
    *index += 1;
    value
}

fn fill_path(cr: &Context, path: &str, color: (f64, f64, f64), alpha: f64) {
    svg_path(cr, path);
    set_color(cr, color, alpha);
    let _ = cr.fill();
}

fn stroke_path(cr: &Context, path: &str, color: (f64, f64, f64), width: f64, alpha: f64) {
    svg_path(cr, path);
    set_color(cr, color, alpha);
    cr.set_line_width(width);
    let _ = cr.stroke();
}

fn circle(cr: &Context, x: f64, y: f64, radius: f64) {
    cr.new_sub_path();
    cr.arc(x, y, radius, 0.0, std::f64::consts::TAU);
    cr.close_path();
}

fn rounded_rect(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let r = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(x + width - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(
        x + width - r,
        y + height - r,
        r,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        x + r,
        y + height - r,
        r,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + r,
        y + r,
        r,
        std::f64::consts::PI,
        std::f64::consts::FRAC_PI_2 * 3.0,
    );
    cr.close_path();
}

fn set_color(cr: &Context, color: (f64, f64, f64), alpha: f64) {
    cr.set_source_rgba(color.0, color.1, color.2, alpha);
}

fn centered(cr: &Context, text: &str, x: f64, y: f64) {
    if let Ok(extents) = cr.text_extents(text) {
        cr.move_to(
            x - extents.width() / 2.0 - extents.x_bearing(),
            y - extents.height() / 2.0 - extents.y_bearing(),
        );
        let _ = cr.show_text(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: u8, number: u8, value: i16) -> [u8; 8] {
        let mut event = [0u8; 8];
        event[4..6].copy_from_slice(&value.to_le_bytes());
        event[6] = kind;
        event[7] = number;
        event
    }

    #[test]
    fn parses_buttons_and_axes() {
        let mut state = PadState::default();
        state.apply(&event(0x01, 0, 1));
        state.apply(&event(0x02, 3, -1234));
        assert!(state.buttons[0]);
        assert!(state.button_seen[0]);
        assert_eq!(state.axes[3], -1234);
        assert!(state.axis_seen[3]);
        assert_eq!(state.events, 2);
        assert!(state.last.contains("Eje 3"));
    }

    #[test]
    fn ignores_initial_axis_events_for_activity() {
        let mut state = PadState::default();
        state.apply(&event(0x82, 1, 0));
        assert!(state.axis_seen[1]);
        assert_eq!(state.events, 0);
    }

    #[test]
    fn draws_a_full_frame() {
        let width = 1000usize;
        let height = 720usize;
        let mut surface = gtk::cairo::ImageSurface::create(
            gtk::cairo::Format::ARgb32,
            width as i32,
            height as i32,
        )
        .unwrap();
        {
            let cr = Context::new(&surface).unwrap();
            cr.set_source_rgba(0.10, 0.10, 0.11, 1.0);
            cr.paint().unwrap();
            let model = match std::env::var("APKSTART_GAMEPAD_MODEL").as_deref() {
                Ok("switch") => Model::SwitchPro,
                Ok("ps3") => Model::Ps3,
                Ok("ps4") => Model::Ps4,
                Ok("ps5") => Model::Ps5,
                _ => Model::Xbox,
            };
            let mut state = PadState::default();
            state.axes[0] = 18000;
            state.axes[1] = -12000;
            state.axes[3] = -9000;
            state.axes[4] = 14000;
            state.axes[2] = 20000;
            state.axes[6] = 32767;
            state.buttons[0] = true;
            state.buttons[4] = true;
            state.last = "Eje 0 (LS·X) = 18000".to_string();
            draw(&cr, width as i32, height as i32, &state, model);
        }
        surface.flush();
        if let Some(path) = std::env::var_os("APKSTART_GAMEPAD_PREVIEW") {
            let stride = surface.stride() as usize;
            let data = surface.data().unwrap();
            let mut ppm = Vec::with_capacity(width * height * 3 + 20);
            ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
            for y in 0..height {
                for x in 0..width {
                    let offset = y * stride + x * 4;
                    ppm.push(data[offset + 2]);
                    ppm.push(data[offset + 1]);
                    ppm.push(data[offset]);
                }
            }
            fs::write(path, ppm).unwrap();
        }
    }

    #[test]
    fn draws_all_controller_skins() {
        for model in Model::ALL {
            let surface =
                gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 560, 360).unwrap();
            {
                let cr = Context::new(&surface).unwrap();
                cr.set_source_rgba(0.10, 0.10, 0.11, 1.0);
                cr.paint().unwrap();
                let state = PadState::default();
                draw(&cr, 560, 360, &state, model);
            }
            surface.flush();
        }
    }

    #[test]
    fn trigger_fraction_handles_rest_and_full() {
        assert_eq!(trigger_fraction(-32767), 0.0);
        assert_eq!(trigger_fraction(0), 0.0);
        assert!((trigger_fraction(16383) - 0.5).abs() < 0.01);
        assert_eq!(trigger_fraction(32767), 1.0);
    }
}
