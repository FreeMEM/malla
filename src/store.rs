//! Guardado en disco: historial, datos recogidos de la malla y preferencias.
//! Ruta: ~/.local/share/malla/ (o $XDG_DATA_HOME/malla).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Conv, Msg, Sample, Target, Trace, Waypoint};

const MAX_MSGS: usize = 5000;
const MAX_SAMPLES: usize = 500;
const MAX_TRACK: usize = 300;
const MAX_TRACES: usize = 100;

static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// En modo demo no se lee ni se escribe nada en disco.
pub fn set_demo() {
    DEMO.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_demo() -> bool {
    DEMO.load(std::sync::atomic::Ordering::Relaxed)
}

fn yes() -> bool {
    true
}

/// Una respuesta automática: si un mensaje contiene `keyword`, se contesta `reply`.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct AutoRule {
    pub keyword: String,
    pub reply: String,
    /// 0 = solo mensajes directos, 1 = solo canales, 2 = los dos.
    #[serde(default)]
    pub scope: u8,
}

fn default_rules() -> Vec<AutoRule> {
    vec![AutoRule { keyword: "ping".into(), reply: "pong 🏓 Te recibo con SNR {snr} dB, {saltos}.".into(), scope: 0 }]
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Prefs {
    /// Avisos de escritorio al llegar mensajes.
    #[serde(default = "yes")]
    pub notify: bool,
    /// Avisar también de los mensajes de canal (no solo directos).
    #[serde(default = "yes")]
    pub notify_channels: bool,
    /// Arrancar escondida en la bandeja.
    #[serde(default)]
    pub start_hidden: bool,
    /// "sistema", "claro" u "oscuro".
    #[serde(default)]
    pub theme: String,
    /// Fuente de teselas del mapa.
    #[serde(default)]
    pub map_source: String,
    /// Mapa oscuro.
    #[serde(default)]
    pub map_night: bool,
    /// Tamaño de la ventana (ancho, alto) y si estaba maximizada.
    #[serde(default)]
    pub window: Option<(i32, i32, bool)>,
    /// Mirar en GitHub si hay una versión nueva al arrancar.
    #[serde(default)]
    pub check_updates: bool,
    /// Respuestas rápidas.
    #[serde(default = "default_quick")]
    pub quick: Vec<String>,
    /// Respuestas automáticas activadas.
    #[serde(default)]
    pub auto_on: bool,
    #[serde(default = "default_rules")]
    pub auto_rules: Vec<AutoRule>,
}

fn default_quick() -> Vec<String> {
    ["¿Me recibes?", "Recibido 👍", "Voy de camino", "Todo bien por aquí", "¿Dónde estás?", "Llámame cuando puedas"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            notify: true,
            notify_channels: true,
            start_hidden: false,
            theme: String::new(),
            map_source: String::new(),
            map_night: false,
            window: None,
            check_updates: false,
            quick: default_quick(),
            auto_on: false,
            auto_rules: default_rules(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub last_target: Option<Target>,
    /// Últimas conexiones distintas, la más reciente primero.
    #[serde(default)]
    pub recent: Vec<Target>,
    #[serde(default)]
    pub messages: Vec<Msg>,
    /// Nombres de nodos conocidos, para mostrar el historial sin conexión.
    #[serde(default)]
    pub names: BTreeMap<u32, String>,
    #[serde(default)]
    pub telemetry: BTreeMap<u32, Vec<Sample>>,
    /// Posiciones recibidas de cada nodo: (hora, lat, lon).
    #[serde(default)]
    pub tracks: BTreeMap<u32, Vec<(u32, f64, f64)>>,
    #[serde(default)]
    pub traces: Vec<Trace>,
    #[serde(default)]
    pub waypoints: BTreeMap<u32, Waypoint>,
    #[serde(default)]
    pub muted: Vec<Conv>,
    #[serde(default)]
    pub prefs: Prefs,
}

impl Saved {
    pub fn add_sample(&mut self, num: u32, s: Sample) {
        let v = self.telemetry.entry(num).or_default();
        v.push(s);
        if v.len() > MAX_SAMPLES {
            let extra = v.len() - MAX_SAMPLES;
            v.drain(..extra);
        }
    }

    pub fn add_track(&mut self, num: u32, t: u32, la: f64, lo: f64) {
        let v = self.tracks.entry(num).or_default();
        if v.last().map(|p| (p.1 - la).abs() < 1e-6 && (p.2 - lo).abs() < 1e-6).unwrap_or(false) {
            return; // misma posición
        }
        v.push((t, la, lo));
        if v.len() > MAX_TRACK {
            let extra = v.len() - MAX_TRACK;
            v.drain(..extra);
        }
    }

    pub fn add_trace(&mut self, t: Trace) {
        self.traces.push(t);
        if self.traces.len() > MAX_TRACES {
            let extra = self.traces.len() - MAX_TRACES;
            self.traces.drain(..extra);
        }
    }

    pub fn add_recent(&mut self, t: Target) {
        self.recent.retain(|x| *x != t);
        self.recent.insert(0, t);
        self.recent.truncate(5);
    }

    pub fn is_muted(&self, c: Conv) -> bool {
        self.muted.contains(&c)
    }
}

fn dir() -> PathBuf {
    gtk::glib::user_data_dir().join("malla")
}

/// Si al arrancar no se pudo leer estado.json y no se pudo apartar, no se guarda nada
/// en toda la sesión: así no se pisa el fichero que no entendemos.
static NO_SAVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Lee estado.json. Si existe pero no se entiende (por ejemplo, lo escribió una versión
/// más nueva), lo aparta como estado.json.roto-<fecha> para que el siguiente guardado no
/// lo pise, y devuelve un aviso para la persona.
pub fn load() -> (Saved, Option<LoadNotice>) {
    if is_demo() {
        return (Saved::default(), None);
    }
    load_from(&dir())
}

/// Aviso de que estado.json no se pudo leer: qué decir y qué fichero enseñar.
pub struct LoadNotice {
    pub title: String,
    pub path: PathBuf,
}

fn load_from(dir: &Path) -> (Saved, Option<LoadNotice>) {
    let path = dir.join("estado.json");
    let why = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Saved::default(), None),
        Err(e) => e.to_string(),
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(s) => return (s, None),
            Err(e) => e.to_string(),
        },
    };
    let aside = aside_path(dir);
    let notice = match std::fs::rename(&path, &aside) {
        Ok(()) => {
            eprintln!("No se pudo leer {} ({why}): apartado en {}", path.display(), aside.display());
            LoadNotice { title: "No se pudo leer el historial guardado: se ha apartado y Malla empieza vacía".into(), path: aside }
        }
        Err(e) => {
            NO_SAVE.store(true, std::sync::atomic::Ordering::Relaxed);
            eprintln!("No se pudo leer {} ({why}) ni apartarlo ({e}): no se guardará nada en esta sesión", path.display());
            LoadNotice { title: "No se pudo leer el historial guardado: Malla no guardará nada en esta sesión".into(), path }
        }
    };
    (Saved::default(), Some(notice))
}

/// estado.json.roto-AAAAMMDD-HHMMSS, sin pisar otro que ya exista.
fn aside_path(dir: &Path) -> PathBuf {
    let stamp = gtk::glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%Y%m%d-%H%M%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "sin-fecha".into());
    let mut p = dir.join(format!("estado.json.roto-{stamp}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("estado.json.roto-{stamp}-{n}"));
        n += 1;
    }
    p
}

/// Prepara el guardado y lo deja para el hilo que escribe a disco. Si llega otro antes
/// de que se escriba, se escribe solo el más nuevo. Para esperar a que esté en disco,
/// `flush()`.
pub fn save(s: &mut Saved) {
    if is_demo() || NO_SAVE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if s.messages.len() > MAX_MSGS {
        let extra = s.messages.len() - MAX_MSGS;
        s.messages.drain(..extra);
    }
    match serde_json::to_vec(s) {
        Ok(b) => writer().queue(b),
        Err(e) => eprintln!("No se pudo preparar el guardado: {e}"),
    }
}

/// Espera a que lo pendiente esté escrito (al cerrar Malla).
pub fn flush() {
    if let Some(w) = WRITER.get() {
        w.wait_idle();
    }
}

#[derive(Default)]
struct Pending {
    next: Option<Vec<u8>>,
    busy: bool,
}

#[derive(Default)]
struct Writer {
    state: std::sync::Mutex<Pending>,
    cv: std::sync::Condvar,
}

static WRITER: std::sync::OnceLock<Writer> = std::sync::OnceLock::new();

fn writer() -> &'static Writer {
    WRITER.get_or_init(|| {
        if let Err(e) = std::thread::Builder::new().name("guardado".into()).spawn(|| writer().run()) {
            eprintln!("No se pudo arrancar el hilo de guardado: {e}");
        }
        Writer::default()
    })
}

impl Writer {
    fn lock(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn queue(&self, b: Vec<u8>) {
        self.lock().next = Some(b);
        self.cv.notify_all();
    }

    fn wait_idle(&self) {
        let mut g = self.lock();
        while g.next.is_some() || g.busy {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn run(&self) {
        loop {
            let b = {
                let mut g = self.lock();
                loop {
                    if let Some(b) = g.next.take() {
                        g.busy = true;
                        break b;
                    }
                    g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            };
            if let Err(e) = write_in(&dir(), &b) {
                eprintln!("No se pudo guardar el estado: {e}");
            }
            self.lock().busy = false;
            self.cv.notify_all();
        }
    }
}

/// Escribe estado.json de forma atómica (fichero temporal + rename), solo legible por
/// la persona: carpeta 0700 y fichero 0600, también si venían más abiertos de antes.
fn write_in(dir: &Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let tmp = dir.join("estado.json.tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(b)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, dir.join("estado.json"))
}

/// Lanzador en ~/.config/autostart para arrancar con la sesión.
pub fn autostart_path() -> PathBuf {
    gtk::glib::user_config_dir().join("autostart").join("es.freemem.Malla.desktop")
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let p = autostart_path();
    if on {
        std::fs::create_dir_all(p.parent().unwrap())?;
        let exe = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_else(|_| "malla".into());
        std::fs::write(
            &p,
            format!(
                "[Desktop Entry]\nType=Application\nName=Malla\nExec={exe} --oculta\nIcon=es.freemem.Malla\nX-GNOME-Autostart-enabled=true\n"
            ),
        )
    } else if p.exists() {
        std::fs::remove_file(p)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("malla-prueba-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn sin_fichero_empieza_vacio_sin_aviso() {
        let d = tmp_dir("vacio");
        let (s, aviso) = load_from(&d);
        assert!(s.messages.is_empty());
        assert!(aviso.is_none());
    }

    #[test]
    fn fichero_ilegible_se_aparta_y_no_se_pisa() {
        let d = tmp_dir("roto");
        std::fs::create_dir_all(&d).unwrap();
        let roto = br#"{"messages": "esto no es una lista"}"#;
        std::fs::write(d.join("estado.json"), roto).unwrap();

        let (s, aviso) = load_from(&d);
        assert!(s.messages.is_empty());
        let aviso = aviso.unwrap();
        assert!(aviso.path.file_name().unwrap().to_string_lossy().starts_with("estado.json.roto-"));
        assert!(!d.join("estado.json").exists());
        let apartados: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("estado.json.roto-"))
            .collect();
        assert_eq!(apartados.len(), 1);

        // El siguiente guardado escribe un estado.json nuevo y deja la copia intacta.
        write_in(&d, b"{}").unwrap();
        assert_eq!(std::fs::read(&apartados[0]).unwrap(), roto);
        assert_eq!(std::fs::read(d.join("estado.json")).unwrap(), b"{}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn estado_solo_legible_por_ti() {
        let d = tmp_dir("permisos");
        write_in(&d, b"{}").unwrap();
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&d.join("estado.json")), 0o600);

        // Instalaciones de antes, con permisos abiertos: se corrigen al guardar.
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o775)).unwrap();
        std::fs::set_permissions(d.join("estado.json"), std::fs::Permissions::from_mode(0o664)).unwrap();
        std::fs::write(d.join("estado.json.tmp"), b"viejo").unwrap();
        std::fs::set_permissions(d.join("estado.json.tmp"), std::fs::Permissions::from_mode(0o664)).unwrap();
        write_in(&d, b"{}").unwrap();
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&d.join("estado.json")), 0o600);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn se_lee_lo_que_se_guarda() {
        let d = tmp_dir("ida-vuelta");
        let mut s = Saved::default();
        s.names.insert(7, "Faro".into());
        write_in(&d, &serde_json::to_vec(&s).unwrap()).unwrap();
        let (l, aviso) = load_from(&d);
        assert!(aviso.is_none());
        assert_eq!(l.names.get(&7).map(String::as_str), Some("Faro"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
