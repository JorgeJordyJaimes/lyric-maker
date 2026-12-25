//! Ventana de Lyric Maker.
//!
//! Alcance del paso 6: previsualización sobre el cabezal, edición de la ficha,
//! parámetros de plantilla, autoguardado del proyecto y exportación con progreso
//! y cancelación.
//!
//! La regla sigue siendo la misma: la UI **no implementa reglas**. Pide, muestra
//! y espera; todo lo que se ve viene calculado desde los crates.

mod lyrics_editor;
mod params;
mod params_apply;

use lyrics_editor::{
    close_gaps, doc_from_lines, has_lines, lines_from_lrc, lrc_from_lines, parse_sync_lines,
    select_lines, with_effective_ends, without_times, EditorLine, GapPlan, LyricsSource,
};

/// Estado completo del editor de letra para la ventana.
#[derive(Serialize)]
struct LyricsState {
    lines: Vec<EditorLine>,
    lyrics: String,
    source: String,
    has_tag: bool,
    has_manual: bool,
    verses: usize,
    synced: usize,
    stanzas: usize,
}

/// Lo que la UI recibe al abrir una canción.
#[derive(Serialize)]
struct ProjectView {
    path: String,
    title: Option<String>,
    duration_ms: i64,
    has_lyrics: bool,
    /// El audio trae una portada embebida, aunque el proyecto la oculte.
    has_audio_cover: bool,
    /// Hay una imagen de disco disponible para la familia Editorial.
    has_badge: bool,
    verses: usize,
    synced: usize,
    stanzas: usize,
    meta: Meta,
    params: Params,
    fps: u32,
    /// Composición y salida de cada formato.
    format_profiles: FormatProfiles,
    /// Fuente de la letra activa: `tag` o `manual`.
    lyrics_source: String,
    /// Marcas de tiempo de los versos, para dibujar el timeline.
    marks_ms: Vec<i64>,
    /// Región del logo en la plantilla, en coordenadas 0–1, para poder moverla.
    wordmark: RegionBox,
    /// Aviso sobre el proyecto guardado de la canción, si no se pudo leer.
    sidecar_warning: Option<String>,
}

/// Caja normalizada de un elemento de la plantilla.
#[derive(Serialize, Clone, Copy)]
struct RegionBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Resultado de aplicar parámetros: región del logo, avisos no fatales y los
/// valores ya normalizados que quedaron en la sesión.
#[derive(Serialize)]
struct ApplyResult {
    wordmark: RegionBox,
    warnings: Vec<String>,
    params: Params,
    format_profiles: FormatProfiles,
}

/// Resultado de escribir o limpiar los tags del audio.
#[derive(Serialize)]
struct TagSaveResult {
    state: LyricsState,
    backup: String,
    /// El archivo de audio se modificó en esta operación.
    audio_changed: bool,
    /// El audio se actualizó, pero algo posterior (vista previa o sidecar) falló.
    warnings: Vec<String>,
}

/// Resultado de volver una canción a sus valores por defecto.
#[derive(Serialize)]
struct ResetResult {
    meta: Meta,
    params: Params,
    fps: u32,
    /// Instantáneas de composición y salida por formato.
    format_profiles: FormatProfiles,
    /// Si tras el reinicio hay una portada del audio disponible.
    has_audio_cover: bool,
    has_badge: bool,
    wordmark: RegionBox,
    warnings: Vec<String>,
}

/// Resultado de una exportación.
#[derive(Serialize)]
struct ClipSummary {
    out: String,
    /// Fotogramas realmente escritos. Puede ser menor que `frames_expected`
    /// si el audio termina antes que el rango pedido (`-shortest`).
    frames: u64,
    /// Fotogramas que se pidieron. Sirve para avisar el recorte.
    frames_expected: u64,
    elapsed_s: f64,
    fps: f64,
    /// Milisegundos componiendo fotogramas (instrumentación del bucle).
    compose_ms: f64,
    /// Milisegundos escribiendo al pipe de FFmpeg.
    write_ms: f64,
    size_bytes: u64,
    /// Degradaciones del render: capas que no se pudieron dibujar.
    warnings: Vec<String>,
}

use params::*;
use params_apply::{
    apply_ui_params, default_params_for, ensure_format_profiles, normalize_params,
    reset_removed_lyric_params,
};

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};

use kumbia_core::{
    AudioRef, LyricDoc, Meta, PieceKind, RenderSpec, RockolaProject, Template, TemplateRef,
    ROCKOLA_SCHEMA,
};
use kumbia_render::overrides;
use kumbia_render::{Renderer, Skin};
use kumbia_tags::{AudioInfo, LyricsStore};

/// Estado compartido de la ventana.
#[derive(Default)]
struct AppState {
    session: Arc<Mutex<Option<Session>>>,
    /// Proyecto rockola abierto en la ventana (aparte de la canción).
    rockola: Arc<Mutex<Option<RockolaSession>>>,
    cancel: Arc<AtomicBool>,
    exporting: Arc<AtomicBool>,
    /// Hay una escritura de tags en curso (bajo el lock de sesión). El
    /// exportador lo consulta con el lock tomado antes de soltarlo: así la
    /// decisión de exportar y la de escribir el audio se serializan entre sí
    /// y FFmpeg nunca lee un audio que se está reescribiendo.
    writing_audio: Arc<AtomicBool>,
    /// Hay una descarga de FFmpeg en curso.
    installing_ffmpeg: Arc<AtomicBool>,
}

/// Restaura la bandera de exportación aunque la función salga por error.
struct ExportGuard(Arc<AtomicBool>);

impl Drop for ExportGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Marca la escritura de audio en curso y la limpia al salir, por cualquier camino.
struct WritingGuard(Arc<AtomicBool>);

impl Drop for WritingGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Libera la bandera de instalación de FFmpeg aunque la descarga falle.
struct FfmpegInstallGuard(Arc<AtomicBool>);

impl Drop for FfmpegInstallGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Bloquea el estado compartido, recuperándose si un pánico anterior lo
/// envenenó.
///
/// Sin esto, un solo pánico dejaba **toda** la app inservible: cada comando
/// devolvía `poisoned lock` hasta reiniciar. Con `into_inner` se recupera el
/// dato, que es lo único que importa — el estado quedó consistente hasta el
/// instante del pánico.
fn lock_session<T>(
    session: &Arc<Mutex<Option<T>>>,
) -> Result<std::sync::MutexGuard<'_, Option<T>>, String> {
    match session.lock() {
        Ok(guard) => Ok(guard),
        Err(poisoned) => Ok(poisoned.into_inner()),
    }
}

/// Todo lo que la ventana necesita de la canción abierta.
struct Session {
    audio: String,
    info: AudioInfo,
    doc: LyricDoc,
    template: Template,
    preview: Renderer,
    preview_width: u32,
    /// Segundo renderer cacheado al otro ancho habitual (play 960 / pausa
    /// hasta 1600): reproducir y pausar dejaban de reconstruirlo todo en
    /// cada transición. Se invalida en cuanto cambia cualquier parámetro,
    /// la letra o la plantilla (ver `refresh_preview` y los rebuilds directos).
    preview_alt: Option<(u32, Renderer)>,
    peaks: Vec<f32>,
    params: Params,
    meta: Meta,
    fps: u32,
    /// Portada activa: la elegida a mano o la embebida en el audio.
    artwork: Option<Vec<u8>>,
    /// Imagen del disco editorial: la elegida a mano o la embebida.
    badge: Option<Vec<u8>>,
    /// Logotipo personalizado del canal; `None` usa el de la plantilla o el oficial.
    logo: Option<Vec<u8>>,
    /// Composición y salida de cada formato.
    format_profiles: FormatProfiles,
    /// Letra original del tag, si existe.
    tag_lrc: Option<String>,
    /// Líneas del tag con fines manuales, si el archivo las trae.
    tag_lines: Option<Vec<EditorLine>>,
    /// Letra manual guardada en el sidecar, si existe.
    manual_lrc: Option<String>,
    manual_lines: Option<Vec<EditorLine>>,
    /// Cuál de las dos se está usando.
    lyrics_source: LyricsSource,
    /// Líneas seleccionadas, ya resueltas.
    lyrics_lines: Vec<EditorLine>,
    /// LRC seleccionado, ya resuelto.
    lyrics_text: String,
}

/// Versión del archivo de proyecto que escribe esta app.
const PROJECT_FILE_SCHEMA: u32 = 4;
/// Primera versión que guarda 60 fps por defecto.
const FPS_60_SCHEMA: u32 = 4;

/// Archivo de proyecto de la canción (se guarda en los datos de la app).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectFile {
    schema: u32,
    meta: Meta,
    params: Params,
    fps: u32,
    /// Composición y salida independientes por formato.
    #[serde(default)]
    format_profiles: FormatProfiles,
    /// LRC escrito o corregido en la app. El audio y sus tags no se tocan.
    #[serde(default)]
    manual_lyrics: Option<String>,
    /// Líneas completas, con fines manuales y separadores de estrofa.
    #[serde(default)]
    manual_lines: Option<Vec<EditorLine>>,
    #[serde(default)]
    lyrics_source: LyricsSource,
}

#[derive(Clone, Serialize)]
struct Progress {
    done: u64,
    total: u64,
}

/// Carpeta de datos de la app (proyectos y respaldos). Nada de esto se crea
/// junto a los archivos de música ni deja residuos en sus carpetas.
fn app_storage_root() -> std::path::PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("kumbia-app-tests");
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(std::path::PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    base.join("Lyric Maker")
}

fn projects_dir() -> std::path::PathBuf {
    app_storage_root().join("projects")
}

fn backups_dir() -> std::path::PathBuf {
    app_storage_root().join("backups")
}

/// Ruta del archivo de proyecto de una canción, dentro de los datos de la app.
fn project_path(audio: &str) -> std::path::PathBuf {
    let key = kumbia_tags::audio_key(std::path::Path::new(audio));
    projects_dir().join(format!("{key}.kumbia.json"))
}

/// Ruta del respaldo del audio, dentro de los datos de la app.
fn audio_backup_path(audio: &str) -> std::path::PathBuf {
    kumbia_tags::backup_path(std::path::Path::new(audio), &backups_dir())
}

/// Rutas heredadas que versiones anteriores creaban junto al audio.
fn legacy_project_path(audio: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{audio}.kumbia.json"))
}

fn legacy_backup_path(audio: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{audio}.kumbia-bak"))
}

static LEGACY_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn move_into_storage(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
    }
}

fn archive_legacy_path(base: &std::path::Path) -> std::path::PathBuf {
    if !base.exists() {
        return base.to_path_buf();
    }
    let parent = base.parent().unwrap_or_else(|| std::path::Path::new("."));
    let name = base
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "legado".into());
    let n = LEGACY_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    parent.join(format!("{name}.legado-{}-{n}", std::process::id()))
}

/// Mueve a los datos de la app los restos que versiones anteriores dejaban
/// junto al audio (`<audio>.kumbia.json` y `<audio>.kumbia-bak`). Así la
/// carpeta de música vuelve a quedar solo con los audios.
fn migrate_legacy_files(audio: &str) {
    let key = kumbia_tags::audio_key(std::path::Path::new(audio));
    let legacy_project = legacy_project_path(audio);
    if legacy_project.is_file() {
        let current = project_path(audio);
        let target = if current.exists() {
            let base = projects_dir().join(format!("{key}.legado.kumbia.json"));
            archive_legacy_path(&base)
        } else {
            current
        };
        let _ = move_into_storage(&legacy_project, &target);
    }
    let legacy_backup = legacy_backup_path(audio);
    if legacy_backup.is_file() {
        let current = audio_backup_path(audio);
        let target = if current.exists() {
            let base = backups_dir().join(format!("{key}.legado.bak"));
            archive_legacy_path(&base)
        } else {
            current
        };
        let _ = move_into_storage(&legacy_backup, &target);
    }
}

/// Proyecto guardado, o el motivo por el que no se pudo leer.
///
/// Un sidecar dañado **no** se silencia: se avisa y se respalda antes de que
/// el próximo autoguardado lo pise, porque pisarlo destruiría lo único
/// recuperable que queda.
/// Tamaño máximo del sidecar que se lee entero a memoria. Un proyecto real
/// pesa decenas de KB; más allá de esto hay algo raro (o un archivo ajeno).
const MAX_SIDECAR_BYTES: u64 = 16 * 1024 * 1024;

/// Tamaño máximo del JSON de un proyecto rockola.
const MAX_ROCKOLA_BYTES: u64 = 16 * 1024 * 1024;

/// Tamaño máximo de una imagen elegida que se lee entera a memoria.
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// Tamaño máximo de un archivo LRC que se importa.
const MAX_LRC_BYTES: u64 = 4 * 1024 * 1024;

/// Lee un archivo de texto con cota de tamaño y mensaje legible.
fn read_text_bounded(path: &std::path::Path, max_bytes: u64, what: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("no se pudo abrir {what}: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "{what} es demasiado grande (máximo {} MiB)",
            max_bytes / (1024 * 1024)
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("no se pudo leer {what}: {e}"))
}

fn normalize_output_path(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let name = path.file_name()?;
    let dir = std::fs::canonicalize(parent).unwrap_or_else(|_| {
        if parent.is_absolute() {
            parent.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(parent)
        }
    });
    Some(dir.join(name))
}

fn same_output_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    let (Some(a), Some(b)) = (normalize_output_path(a), normalize_output_path(b)) else {
        return false;
    };
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Rechaza destinos que pisarían el audio, su proyecto o su respaldo.
fn ensure_safe_session_output(
    out: &std::path::Path,
    audio: &std::path::Path,
) -> Result<(), String> {
    let audio_str = audio.to_string_lossy();
    let protected = [
        project_path(&audio_str),
        legacy_project_path(&audio_str),
        audio_backup_path(&audio_str),
        legacy_backup_path(&audio_str),
    ];
    if same_output_path(out, audio) || protected.iter().any(|path| same_output_path(out, path)) {
        return Err(
            "el destino no puede coincidir con el audio, su proyecto ni su respaldo".into(),
        );
    }
    Ok(())
}

fn load_project(audio: &str, info: &AudioInfo) -> Result<(ProjectFile, Option<String>), String> {
    let fallback = ProjectFile {
        schema: PROJECT_FILE_SCHEMA,
        meta: info.meta(),
        params: Params::default(),
        fps: 60,
        format_profiles: FormatProfiles::new(),
        manual_lyrics: None,
        manual_lines: None,
        lyrics_source: LyricsSource::Tag,
    };
    let mut path = project_path(audio);
    // Los sidecars viejos junto al audio se mudan a los datos de la app al
    // abrir la canción: la carpeta del usuario no conserva residuos.
    migrate_legacy_files(audio);
    if !path.exists() {
        let legacy = legacy_project_path(audio);
        if legacy.is_file() {
            path = legacy;
        }
    }
    // Sin proyecto guardado no hay nada que recuperar: sesión nueva desde los tags.
    let meta = match std::fs::metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((fallback, None)),
        Err(e) => return Err(sidecar_read_error(&e)),
    };
    // Existe pero no se puede leer: error duro antes que degradar en silencio
    // (la próxima escritura pisaría un proyecto que solo estaba bloqueado).
    let raw = if meta.len() > MAX_SIDECAR_BYTES {
        let aviso = corrupt_sidecar_warning(&path, "es demasiado grande");
        return Ok((fallback, Some(aviso)));
    } else {
        match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) => return Err(sidecar_read_error(&e)),
        }
    };
    // Una versión futura no se degrada a defaults: el autoguardado pisaría
    // el archivo nuevo con valores viejos. Se rechaza con error legible y el
    // archivo queda intacto en su sitio. Se lee solo `schema` primero: un
    // formato futuro puede no deserializar ya como el `ProjectFile` actual.
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
        if let Some(schema) = value.get("schema").and_then(serde_json::Value::as_u64) {
            if schema > u64::from(PROJECT_FILE_SCHEMA) {
                return Err(format!(
                    "El proyecto guardado de esta canción es de una versión más nueva \
                     (schema {schema}) que esta aplicación no conoce (schema {PROJECT_FILE_SCHEMA}). \
                     Actualiza la aplicación o abre el proyecto con ella; el archivo no se tocó."
                ));
            }
        }
    }
    match serde_json::from_str::<ProjectFile>(&raw) {
        Ok(mut file) if (1..=PROJECT_FILE_SCHEMA).contains(&file.schema) => {
            // Los proyectos viejos se guardaron con 30 fps por defecto. Al
            // abrirlos se migran a 60, pero un 60 explícito se conserva.
            if file.schema < FPS_60_SCHEMA {
                if file.fps == 30 {
                    file.fps = 60;
                }
                for profile in file.format_profiles.values_mut() {
                    if profile.fps == 30 {
                        profile.fps = 60;
                    }
                }
            }
            file.fps = normalize_fps(file.fps);
            for profile in file.format_profiles.values_mut() {
                profile.fps = normalize_fps(profile.fps);
            }
            Ok((file, None))
        }
        Ok(_) => Ok((
            fallback,
            Some(corrupt_sidecar_warning(
                &path,
                "es de una versión que esta app no reconoce",
            )),
        )),
        Err(_) => Ok((
            fallback,
            Some(corrupt_sidecar_warning(&path, "está dañado")),
        )),
    }
}

fn sidecar_read_error(e: &std::io::Error) -> String {
    format!(
        "No se pudo leer el proyecto guardado de esta canción ({e}). \
         Ciérralo si otra aplicación lo está usando y vuelve a abrir la canción."
    )
}

/// Preserva el sidecar corrupto en un respaldo y arma el aviso honesto: la
/// copia lleva el resultado real (antes se afirmaba una copia que podía no
/// haberse hecho) y nunca pisa un respaldo anterior.
fn corrupt_sidecar_warning(path: &std::path::Path, motivo: &str) -> String {
    match preserve_sidecar_copy(path) {
        Some(backup) => format!(
            "El proyecto guardado de esta canción {motivo}; se usaron los tags. \
             Hay una copia en {}. Si el problema era temporal, ciérralo y vuelve a abrir.",
            backup.display()
        ),
        None => format!(
            "El proyecto guardado de esta canción {motivo}; se usaron los tags. \
             No se pudo guardar una copia de respaldo: revisa los permisos de la carpeta."
        ),
    }
}

fn preserve_sidecar_copy(path: &std::path::Path) -> Option<std::path::PathBuf> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let first = path.with_extension("bak");
    if !first.exists() {
        return std::fs::copy(path, &first).ok().map(|_| first);
    }
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let backup =
        std::path::PathBuf::from(format!("{}-{}-{n}", first.display(), std::process::id()));
    std::fs::copy(path, &backup).ok().map(|_| backup)
}

/// Lee una imagen elegida (del sidecar o del diálogo) con cota de tamaño:
/// las rutas del sidecar pueden ser ajenas y un archivo descomunal no debe
/// entrar entero a memoria.
fn read_image_bounded(path: &str) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "la imagen supera los {} MiB permitidos",
            MAX_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn has_text(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|text| !text.trim().is_empty())
}

fn selected_lines_view(session: &Session) -> Vec<EditorLine> {
    with_effective_ends(session.lyrics_lines.clone(), &session.doc)
}

fn set_selected_lyrics(session: &mut Session, source: LyricsSource, lines: Vec<EditorLine>) {
    session.lyrics_source = source;
    session.lyrics_lines = lines;
    session.lyrics_text = lrc_from_lines(&session.lyrics_lines);
    session.doc = doc_from_lines(&session.lyrics_lines);
}

fn lyrics_view(session: &Session) -> LyricsState {
    LyricsState {
        lines: selected_lines_view(session),
        lyrics: session.lyrics_text.clone(),
        source: session.lyrics_source.as_str().to_string(),
        has_tag: session.tag_lines.as_ref().is_some_and(|l| has_lines(l))
            || has_text(&session.tag_lrc),
        has_manual: session.manual_lines.as_ref().is_some_and(|l| has_lines(l))
            || has_text(&session.manual_lrc),
        verses: session.doc.len(),
        synced: session
            .doc
            .stanzas
            .iter()
            .flatten()
            .filter(|cue| cue.is_synced())
            .count(),
        stanzas: session.doc.stanzas.len(),
    }
}

pub(crate) fn resolve_template_id(params: &Params) -> &str {
    match params.template.as_deref().map(str::trim) {
        Some(id) if !id.is_empty() => id,
        _ if params.format == "vertical" => "LYRICS_V",
        _ => "LYRICS_H_DER",
    }
}

/// Resuelve la portada activa: la elegida a mano o la embebida en el audio.
///
/// Un archivo elegido que ya no se puede leer no rompe la sesión: se avisa y
/// se conserva la portada del audio.
fn resolve_artwork(
    path: Option<&str>,
    embedded: Option<&[u8]>,
) -> (Option<Vec<u8>>, Option<String>) {
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        return (embedded.map(|b| b.to_vec()), None);
    };
    match read_image_bounded(path) {
        Ok(bytes) if !bytes.is_empty() => (Some(bytes), None),
        Ok(_) => (
            embedded.map(|b| b.to_vec()),
            Some(format!(
                "La imagen elegida «{path}» está vacía; se usa la portada del audio."
            )),
        ),
        Err(e) => (
            embedded.map(|b| b.to_vec()),
            Some(format!(
                "No se pudo leer la imagen «{path}»: {e}. Se usa la portada del audio."
            )),
        ),
    }
}

/// Portada de la canción: una imagen elegida, la del audio o ninguna.
///
/// `hidden` gana sobre todo lo demás: el usuario pidió quitar la imagen y el
/// proyecto debe seguir sin ella aunque el audio traiga una portada.
fn resolve_song_artwork(
    path: Option<&str>,
    embedded: Option<&[u8]>,
    hidden: bool,
) -> (Option<Vec<u8>>, Option<String>) {
    if hidden {
        return (None, None);
    }
    resolve_artwork(path, embedded)
}

/// Resuelve el logotipo editorial: propio si existe, oficial en caso contrario.
fn resolve_editorial_logo(path: Option<&str>) -> (Option<Vec<u8>>, Option<String>) {
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        return (None, None);
    };
    match read_image_bounded(path) {
        Ok(bytes) if !bytes.is_empty() => (Some(bytes), None),
        Ok(_) => (
            None,
            Some(format!(
                "El logo «{path}» está vacío; se usa el logo de la plantilla o del canal."
            )),
        ),
        Err(e) => (
            None,
            Some(format!(
                "No se pudo leer el logo «{path}»: {e}. Se usa el logo de la plantilla o del canal."
            )),
        ),
    }
}

/// Posición del logo que el usuario fijó a mano, en coordenadas 0-1.
///
/// Vive en `kumbia_render::overrides` para que la ventana y la CLI lean el
/// mismo archivo: si no, el mismo proyecto producía dos videos distintos
/// según la puerta de exportación.
fn parse_template(params: &Params) -> Result<Template, String> {
    let id = resolve_template_id(params);
    let mut template = kumbia_render::embedded_template(id)
        .or_else(|_| {
            let fallback = if params.format == "vertical" {
                "LYRICS_V"
            } else {
                "LYRICS_H_DER"
            };
            kumbia_render::embedded_template(fallback)
        })
        .map_err(|e| e.to_string())?;

    // Compatibilidad: el ajuste global viejo solo aplica mientras el proyecto
    // no tenga su propio logo ajustado.
    if !params.logo_customized {
        overrides::apply(&mut template);
    }

    Ok(template)
}

/// Borra la posición global vieja del logo para una plantilla.
///
/// Solo se usa al restablecer el logo: el ajuste nuevo vive en el proyecto.
#[tauri::command]
async fn clear_wordmark(template: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        overrides::update(|map| map.remove(&template).is_some()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("no se pudo restablecer el logo: {e}"))?
}

/// Resolución de trabajo según el formato.
fn preview_spec(format: &str, width: u32) -> RenderSpec {
    let width = width.clamp(320, 1920);
    let (w, h) = if format == "vertical" {
        (width, width * 16 / 9)
    } else {
        (width, width * 9 / 16)
    };
    RenderSpec {
        width: w,
        height: h,
        fps: 60,
        // El preview no pasa por x264; este CRF solo completa el contrato.
        crf: 20,
    }
}

fn export_spec(format: &str, _fps: u32) -> RenderSpec {
    let (width, height) = if format == "vertical" {
        (1080, 1920)
    } else {
        (1920, 1080)
    };
    RenderSpec {
        width,
        height,
        fps: default_fps(),
        crf: kumbia_core::EXPORT_CRF,
    }
}

/// Escribe el sidecar del proyecto de forma atómica.
#[allow(clippy::too_many_arguments)]
fn write_project(
    audio: &str,
    meta: &Meta,
    params: &Params,
    fps: u32,
    format_profiles: &FormatProfiles,
    manual_lyrics: Option<&str>,
    manual_lines: Option<&[EditorLine]>,
    lyrics_source: LyricsSource,
) -> Result<(), String> {
    let file = ProjectFile {
        schema: PROJECT_FILE_SCHEMA,
        meta: meta.clone(),
        params: params.clone(),
        fps,
        format_profiles: format_profiles.clone(),
        manual_lyrics: manual_lyrics.map(str::to_string),
        manual_lines: manual_lines.map(<[EditorLine]>::to_vec),
        lyrics_source,
    };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    let target = project_path(audio);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Temporal único por escritura + fsync + rename: dos instancias no se
    // pisan el temporal y un corte de energía no deja un sidecar a medias.
    kumbia_render::atomic_write(&target, json.as_bytes()).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn build_preview(
    doc: &LyricDoc,
    template: &Template,
    info: &AudioInfo,
    artwork: Option<&[u8]>,
    badge: Option<&[u8]>,
    logo: Option<&[u8]>,
    peaks: &[f32],
    params: &Params,
    meta: &Meta,
    width: u32,
) -> Result<Renderer, String> {
    let spec = preview_spec(&params.format, width);
    let skin = Skin::embedded_for(&template.id);

    // Mismo camino que la exportación: `Params` → manifiesto → `manifest_look`.
    let mut template = template.clone();
    apply_ui_params(&mut template, params);
    let look = kumbia_render::manifest_look(&template);

    // Misma construcción única que la exportación y la CLI.
    let renderer = kumbia_render::renderer_from_look(
        &skin,
        &spec,
        &template,
        doc,
        info.duration_ms,
        meta,
        meta.bpm.or(info.bpm),
        &look,
        artwork,
        badge,
        logo,
        peaks,
        (info.duration_ms - look.end_screen.duration_ms).max(0),
    )
    .map_err(|e| e.to_string())?;
    Ok(renderer)
}

/// Reconstruye la previsualización con la letra y parámetros actuales.
fn refresh_preview(session: &mut Session) -> Result<(), String> {
    session.preview = build_preview(
        &session.doc,
        &session.template,
        &session.info,
        session.artwork.as_deref(),
        session.badge.as_deref(),
        session.logo.as_deref(),
        &session.peaks,
        &session.params,
        &session.meta,
        session.preview_width,
    )?;
    session.preview_alt = None;
    Ok(())
}

#[tauri::command]
async fn open_audio(path: String, state: State<'_, AppState>) -> Result<ProjectView, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<ProjectView, String> {
        let info = kumbia_tags::FileStore
            .read(std::path::Path::new(&path))
            .map_err(|e| e.to_string())?;

        let (mut saved, mut sidecar_warning) = load_project(&path, &info)?;
        let tag_lrc = info.lrc.clone().filter(|text| !text.trim().is_empty());
        let tag_lines = info
            .sync_json
            .as_deref()
            .and_then(parse_sync_lines)
            .or_else(|| tag_lrc.as_deref().map(lines_from_lrc));
        let manual_lrc = saved
            .manual_lyrics
            .clone()
            .filter(|text| !text.trim().is_empty());
        let manual_lines = saved
            .manual_lines
            .clone()
            .filter(|lines| has_lines(lines))
            .or_else(|| manual_lrc.as_deref().map(lines_from_lrc));
        let (lyrics_source, lyrics_lines) =
            select_lines(&tag_lines, &manual_lines, saved.lyrics_source);
        let lyrics_text = lrc_from_lines(&lyrics_lines);
        let doc = doc_from_lines(&lyrics_lines);
        saved.manual_lyrics = manual_lrc.clone();
        saved.manual_lines = manual_lines.clone();
        saved.lyrics_source = lyrics_source;
        let template = parse_template(&saved.params)?;
        let peaks =
            kumbia_render::waveform::analyze(std::path::Path::new(&path), 220).unwrap_or_default();

        // La portada elegida a mano gana; si no se puede leer, se avisa y se
        // conserva la del audio para no dejar el proyecto sin imagen.
        let (artwork, artwork_warning) = resolve_song_artwork(
            saved.params.artwork_path.as_deref(),
            info.artwork.as_deref(),
            saved.params.artwork_none,
        );
        if let Some(msg) = artwork_warning {
            saved.params.artwork_path = None;
            sidecar_warning = Some(match sidecar_warning {
                Some(prev) => format!("{prev} {msg}"),
                None => msg,
            });
        }
        let (badge, badge_warning) =
            resolve_artwork(saved.params.badge_path.as_deref(), info.artwork.as_deref());
        if let Some(msg) = badge_warning {
            saved.params.badge_path = None;
            sidecar_warning = Some(match sidecar_warning {
                Some(prev) => format!("{prev} {msg}"),
                None => msg,
            });
        }
        let (logo, logo_warning) =
            resolve_editorial_logo(saved.params.editorial_logo_path.as_deref());
        if let Some(msg) = logo_warning {
            saved.params.editorial_logo_path = None;
            sidecar_warning = Some(match sidecar_warning {
                Some(prev) => format!("{prev} {msg}"),
                None => msg,
            });
        }

        normalize_params(&mut saved.params);
        reset_removed_lyric_params(&mut saved.params, &template);
        let format_profiles =
            ensure_format_profiles(&saved.params, saved.fps, saved.format_profiles.clone());

        let marks_ms = doc
            .stanzas
            .iter()
            .flatten()
            .filter_map(|c| c.start_ms)
            .collect::<Vec<_>>();

        let preview = build_preview(
            &doc,
            &template,
            &info,
            artwork.as_deref(),
            badge.as_deref(),
            logo.as_deref(),
            &peaks,
            &saved.params,
            &saved.meta,
            1200,
        )?;

        let view = ProjectView {
            path: path.clone(),
            title: info.title.clone(),
            duration_ms: info.duration_ms,
            has_lyrics: has_lines(&lyrics_lines),
            has_audio_cover: info.artwork.is_some(),
            has_badge: badge.is_some(),
            verses: doc.len(),
            synced: doc
                .stanzas
                .iter()
                .flatten()
                .filter(|c| c.is_synced())
                .count(),
            stanzas: doc.stanzas.len(),
            meta: saved.meta.clone(),
            params: saved.params.clone(),
            fps: saved.fps,
            format_profiles: format_profiles.clone(),
            lyrics_source: lyrics_source.as_str().to_string(),
            marks_ms,
            wordmark: preview
                .wordmark_box()
                .map(|(x, y, w, h)| RegionBox { x, y, w, h })
                .or_else(|| {
                    template.regions.get("wordmark").map(|r| RegionBox {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    })
                })
                .unwrap_or(RegionBox {
                    x: 0.895,
                    y: 0.065,
                    w: 0.06,
                    h: 0.095,
                }),
            sidecar_warning,
        };

        let mut slot = lock_session(&session_lock)?;
        *slot = Some(Session {
            audio: path,
            info,
            doc,
            template,
            preview,
            preview_width: 1200,
            preview_alt: None,
            peaks,
            params: saved.params,
            meta: saved.meta,
            fps: saved.fps,
            artwork,
            badge,
            logo,
            format_profiles,
            tag_lrc,
            tag_lines,
            manual_lrc,
            manual_lines,
            lyrics_source,
            lyrics_lines,
            lyrics_text,
        });

        Ok(view)
    })
    .await
    .map_err(|e| format!("no se pudo abrir el audio: {e}"))?
}

/// Respuesta de preview: `[ancho u32 LE][alto u32 LE][RGBA recto…]`.
///
/// Sin PNG: el encode (copia + desmultiplicar + deflate) en el backend y el
/// decode en el WebView costaban de forma comparable a componer el fotograma.
/// El lienzo de preview es opaco en la práctica, así que el camino rápido no
/// copia de más; con transparencia se des-multiplica en `kumbia-paint`.
fn raster_response(raster: &kumbia_render::Raster) -> tauri::ipc::Response {
    let rgba = raster.to_unpremultiplied_rgba();
    let mut bytes = Vec::with_capacity(8 + rgba.len());
    bytes.extend_from_slice(&raster.width().to_le_bytes());
    bytes.extend_from_slice(&raster.height().to_le_bytes());
    bytes.extend_from_slice(&rgba);
    tauri::ipc::Response::new(bytes)
}

/// Sesión de la rockola abierta: proyecto completo más su renderer de preview.
struct RockolaSession {
    project: RockolaProject,
    /// Ruta del JSON guardado (vacía mientras el proyecto es nuevo).
    path: String,
    base_dir: std::path::PathBuf,
    preview: Renderer,
    preview_width: u32,
}

/// Lo que la ventana necesita de la rockola abierta.
#[derive(Serialize)]
struct RockolaView {
    project: RockolaProject,
    path: String,
    base_dir: String,
    /// Ruta resuelta del audio maestro, para cargarla en el reproductor.
    audio_path: String,
    /// Archivos referenciados que no existen (audio o imágenes).
    missing: Vec<String>,
    /// Imágenes que existen pero no se pudieron leer (p. ej. demasiado grandes).
    warnings: Vec<String>,
}

fn rockola_resolve(base: &std::path::Path, rel: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn rockola_missing(project: &RockolaProject, base: &std::path::Path) -> Vec<String> {
    let mut missing = Vec::new();
    let audio = rockola_resolve(base, &project.audio.path);
    if !audio.exists() {
        missing.push(audio.display().to_string());
    }
    for seg in &project.segments {
        for rel in [&seg.artwork_path, &seg.artist_photo_path]
            .into_iter()
            .flatten()
        {
            let p = rockola_resolve(base, rel);
            if !p.exists() {
                missing.push(p.display().to_string());
            }
        }
    }
    for cue in &project.photo_cues {
        let p = rockola_resolve(base, &cue.image_path);
        if !p.exists() {
            missing.push(p.display().to_string());
        }
    }
    missing
}

/// Imágenes del proyecto rockola ya leídas del disco, en el orden del proyecto.
struct RockolaImages {
    artworks: Vec<Option<Vec<u8>>>,
    photos: Vec<Option<Vec<u8>>>,
    cues: Vec<Vec<u8>>,
    warnings: Vec<String>,
}

fn rockola_read_images(project: &RockolaProject, base: &std::path::Path) -> RockolaImages {
    let mut warnings = Vec::new();
    let mut read_image = |rel: &str, label: &str| -> Option<Vec<u8>> {
        let rel = rel.trim();
        if rel.is_empty() {
            return None;
        }
        let path = rockola_resolve(base, rel);
        if !path.exists() {
            // Ya figura en `missing`: no hace falta duplicarlo como aviso.
            return None;
        }
        match read_image_bounded(&path.to_string_lossy()) {
            Ok(bytes) if !bytes.is_empty() => Some(bytes),
            Ok(_) => {
                warnings.push(format!("La {label} «{}» está vacía.", path.display()));
                None
            }
            Err(e) => {
                warnings.push(format!(
                    "No se pudo leer la {label} «{}»: {e}",
                    path.display()
                ));
                None
            }
        }
    };
    let artworks = project
        .segments
        .iter()
        .map(|s| {
            s.artwork_path
                .as_deref()
                .and_then(|r| read_image(r, "portada"))
        })
        .collect();
    let photos = project
        .segments
        .iter()
        .map(|s| {
            s.artist_photo_path
                .as_deref()
                .and_then(|r| read_image(r, "foto del artista"))
        })
        .collect();
    let cues = project
        .photo_cues
        .iter()
        .map(|c| read_image(&c.image_path, "foto de época").unwrap_or_default())
        .collect();
    RockolaImages {
        artworks,
        photos,
        cues,
        warnings,
    }
}

fn rockola_template(project: &RockolaProject) -> Result<Template, String> {
    let template_id = kumbia_render::rockola_template_id(&project.template.id);
    let mut template = kumbia_render::embedded_template(template_id).map_err(|e| e.to_string())?;
    if !template.layout.is_rockola() {
        return Err(format!(
            "la plantilla {template_id} no es una plantilla del formato Rockola"
        ));
    }
    for (key, value) in &project.template.params {
        if let Some(spec) = template.params.get_mut(key) {
            spec.default = value.clone();
        }
    }
    Ok(template)
}

fn rockola_views(
    project: &RockolaProject,
) -> (
    Vec<kumbia_render::RockolaSegmentView>,
    Vec<kumbia_render::RockolaCueView>,
) {
    (
        project
            .segments
            .iter()
            .map(|s| kumbia_render::RockolaSegmentView {
                start_ms: s.start_ms,
                end_ms: s.end_ms,
                title: s.meta.title.clone(),
                artist: s.meta.artist.clone(),
                album: s.meta.album.clone(),
                year: s.meta.year,
                lyrics: s
                    .lyric_lines
                    .iter()
                    .filter(|line| !line.blank)
                    .map(|line| line.text.trim().to_string())
                    .filter(|line| !line.is_empty())
                    .collect(),
            })
            .collect(),
        project
            .photo_cues
            .iter()
            .map(|c| kumbia_render::RockolaCueView {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                caption: c.caption.clone(),
            })
            .collect(),
    )
}

fn build_rockola_preview(
    project: &RockolaProject,
    base: &std::path::Path,
    width: u32,
) -> Result<(Renderer, Vec<String>), String> {
    let template = rockola_template(project)?;
    let template_id = kumbia_render::rockola_template_id(&project.template.id);
    let skin = Skin::embedded_for(template_id);
    let spec = RenderSpec {
        width,
        height: (width * 9 / 16).max(1),
        fps: 60,
        crf: kumbia_core::EXPORT_CRF,
    };
    let doc = project.merged_lyrics();
    let meta = project
        .segments
        .first()
        .map(|s| s.meta.clone())
        .unwrap_or_default();
    let look = kumbia_render::manifest_look(&template);
    let (seg_views, cue_views) = rockola_views(project);
    let images = rockola_read_images(project, base);
    let (seg_art, seg_photos, cue_images) = (images.artworks, images.photos, images.cues);
    let fade_ms = template
        .param_default("rockola_fade_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(600.0) as i64;
    let renderer = kumbia_render::renderer_from_look(
        &skin,
        &spec,
        &template,
        &doc,
        project.audio.duration_ms,
        &meta,
        None,
        &look,
        None,
        None,
        None,
        &[],
        project.audio.duration_ms,
    )
    .map_err(|e| e.to_string())?;
    Ok((
        renderer.with_rockola(
            seg_views, cue_views, seg_art, seg_photos, cue_images, fade_ms,
        ),
        images.warnings,
    ))
}

fn rockola_view(
    project: &RockolaProject,
    path: &str,
    base: &std::path::Path,
    warnings: Vec<String>,
) -> RockolaView {
    RockolaView {
        project: project.clone(),
        path: path.to_string(),
        base_dir: base.display().to_string(),
        audio_path: rockola_resolve(base, &project.audio.path)
            .display()
            .to_string(),
        missing: rockola_missing(project, base),
        warnings,
    }
}

/// Abre un proyecto rockola (`.kumbia-rockola.json`) y arma su preview.
#[tauri::command]
async fn load_rockola_project(
    path: String,
    state: State<'_, AppState>,
) -> Result<RockolaView, String> {
    let rockola_lock = Arc::clone(&state.rockola);
    tauri::async_runtime::spawn_blocking(move || -> Result<RockolaView, String> {
        let raw = read_text_bounded(
            std::path::Path::new(&path),
            MAX_ROCKOLA_BYTES,
            "el proyecto rockola",
        )?;
        let mut project: RockolaProject = serde_json::from_str(&raw)
            .map_err(|e| format!("el proyecto rockola no se pudo leer: {e}"))?;
        // Los proyectos anteriores a 0.2.x guardaban 30 fps: se migran a 60.
        if project.render.fps == 30 {
            project.render.fps = 60;
        }
        project.template.id = kumbia_render::rockola_template_id(&project.template.id).to_string();
        project.validate()?;
        let base = std::path::Path::new(&path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let (preview, warnings) = build_rockola_preview(&project, &base, 960)?;
        let view = rockola_view(&project, &path, &base, warnings);
        let mut slot = lock_session(&rockola_lock)?;
        *slot = Some(RockolaSession {
            project,
            path,
            base_dir: base,
            preview,
            preview_width: 960,
        });
        Ok(view)
    })
    .await
    .map_err(|e| format!("no se pudo abrir la rockola: {e}"))?
}

/// Crea un proyecto rockola nuevo desde un audio maestro ya pegado fuera.
#[tauri::command]
async fn new_rockola_project(
    audio_path: String,
    state: State<'_, AppState>,
) -> Result<RockolaView, String> {
    let rockola_lock = Arc::clone(&state.rockola);
    tauri::async_runtime::spawn_blocking(move || -> Result<RockolaView, String> {
        let info = kumbia_tags::FileStore
            .read(std::path::Path::new(&audio_path))
            .map_err(|e| format!("no se pudo leer el audio maestro: {e}"))?;
        if info.duration_ms <= 0 {
            return Err("el audio maestro no tiene una duración válida".into());
        }
        let project = RockolaProject {
            schema: ROCKOLA_SCHEMA,
            kind: PieceKind::Rockola,
            audio: AudioRef {
                path: audio_path.clone(),
                duration_ms: info.duration_ms,
            },
            template: TemplateRef {
                id: kumbia_render::ROCKOLA_TEMPLATE_ID.into(),
                params: Default::default(),
            },
            render: RenderSpec {
                width: 1920,
                height: 1080,
                fps: 60,
                crf: kumbia_core::EXPORT_CRF,
            },
            segments: vec![kumbia_core::RockolaSegment {
                start_ms: 0,
                end_ms: info.duration_ms,
                meta: info.meta(),
                artwork_path: None,
                artist_photo_path: None,
                lyric_lines: Vec::new(),
            }],
            photo_cues: Vec::new(),
        };
        project.validate()?;
        let base = std::path::Path::new(&audio_path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let (preview, warnings) = build_rockola_preview(&project, &base, 960)?;
        let view = rockola_view(&project, "", &base, warnings);
        let mut slot = lock_session(&rockola_lock)?;
        *slot = Some(RockolaSession {
            project,
            path: String::new(),
            base_dir: base,
            preview,
            preview_width: 960,
        });
        Ok(view)
    })
    .await
    .map_err(|e| format!("no se pudo crear la rockola: {e}"))?
}

/// Guarda el proyecto rockola con escritura atómica y rehace su preview.
///
/// Si se guarda en otra carpeta, las rutas relativas existentes se vuelven
/// absolutas para que no dejen de encontrarse las imágenes ni el audio.
#[tauri::command]
async fn save_rockola_project(
    path: String,
    project: RockolaProject,
    state: State<'_, AppState>,
) -> Result<RockolaView, String> {
    let rockola_lock = Arc::clone(&state.rockola);
    tauri::async_runtime::spawn_blocking(move || -> Result<RockolaView, String> {
        let mut project = project;
        if project.render.fps == 30 {
            project.render.fps = 60;
        }
        project.template.id = kumbia_render::rockola_template_id(&project.template.id).to_string();
        project.validate()?;
        let mut slot = lock_session(&rockola_lock)?;
        let base = std::path::Path::new(&path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        if let Some(current) = slot.as_ref() {
            if current.base_dir != base {
                rockola_rebase_paths(&mut project, &current.base_dir);
            }
        }
        // La vista previa se construye antes de escribir: si falla, el archivo
        // anterior queda intacto.
        let (preview, warnings) = build_rockola_preview(&project, &base, 960)?;
        let json = serde_json::to_string_pretty(&project)
            .map_err(|e| format!("no se pudo escribir el proyecto: {e}"))?;
        kumbia_render::atomic_write(std::path::Path::new(&path), json.as_bytes())
            .map_err(|e| format!("no se pudo guardar el proyecto: {e}"))?;
        let view = rockola_view(&project, &path, &base, warnings);
        *slot = Some(RockolaSession {
            project,
            path,
            base_dir: base,
            preview,
            preview_width: 960,
        });
        Ok(view)
    })
    .await
    .map_err(|e| format!("no se pudo guardar la rockola: {e}"))?
}

/// Pasa a absolutas las rutas relativas del proyecto ancladas en `old_base`.
fn rockola_rebase_paths(project: &mut RockolaProject, old_base: &std::path::Path) {
    let rebase = |rel: &mut String| {
        if rel.trim().is_empty() || std::path::Path::new(rel.as_str()).is_absolute() {
            return;
        }
        *rel = rockola_resolve(old_base, rel).display().to_string();
    };
    rebase(&mut project.audio.path);
    for seg in &mut project.segments {
        if let Some(path) = &mut seg.artwork_path {
            rebase(path);
        }
        if let Some(path) = &mut seg.artist_photo_path {
            rebase(path);
        }
    }
    for cue in &mut project.photo_cues {
        rebase(&mut cue.image_path);
    }
}

/// Cambia la plantilla de la rockola abierta y reconstruye su preview en
/// memoria. El proyecto se guarda en disco recién cuando el usuario guarda o
/// exporta, igual que el resto de los cambios del editor.
#[tauri::command]
async fn set_rockola_template(
    template_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let canonical = kumbia_render::rockola_template_id(&template_id).to_string();
    if !kumbia_render::rockola_template_catalog()
        .iter()
        .any(|item| item.id == canonical)
    {
        return Err(format!(
            "la plantilla {template_id} no es una plantilla del formato Rockola"
        ));
    }
    let rockola_lock = Arc::clone(&state.rockola);
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut slot = lock_session(&rockola_lock)?;
        let session = slot.as_mut().ok_or("no hay rockola abierta")?;
        if session.project.template.id == canonical {
            return Ok(());
        }
        let mut trial = session.project.clone();
        trial.template.id = canonical;
        trial.validate()?;
        let (fresh, _) = build_rockola_preview(&trial, &session.base_dir, session.preview_width)?;
        session.project = trial;
        session.preview = fresh;
        Ok(())
    })
    .await
    .map_err(|e| format!("no se pudo cambiar la plantilla de la rockola: {e}"))?
}

/// Fotograma de la rockola en el instante pedido (mismo formato que `preview_frame`).
#[tauri::command]
async fn rockola_preview_frame(
    t_ms: i64,
    width: Option<u32>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let rockola_lock = Arc::clone(&state.rockola);
    tauri::async_runtime::spawn_blocking(move || -> Result<tauri::ipc::Response, String> {
        let mut slot = lock_session(&rockola_lock)?;
        let session = slot.as_mut().ok_or("no hay rockola abierta")?;
        if let Some(requested) = width {
            let requested = requested.clamp(320, 1920);
            if (requested as i64 - session.preview_width as i64).abs() > 80 {
                let (fresh, _) =
                    build_rockola_preview(&session.project, &session.base_dir, requested)?;
                session.preview = fresh;
                session.preview_width = requested;
            }
        }
        let raster = session.preview.compose(t_ms.max(0));
        Ok(raster_response(raster))
    })
    .await
    .map_err(|e| format!("no se pudo generar la vista previa: {e}"))?
}

/// Exporta la rockola abierta. Reusa el progreso y la cancelación existentes.
#[tauri::command]
async fn export_rockola(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    out: String,
    from_s: f64,
    seconds: Option<f64>,
) -> Result<ClipSummary, String> {
    if !from_s.is_finite() || from_s < 0.0 {
        return Err("el inicio del clip no puede ser negativo".into());
    }
    if let Some(s) = seconds {
        if !s.is_finite() || s <= 0.0 || s > 3600.0 {
            return Err("la duración del clip debe estar entre 0 y 3600 segundos".into());
        }
    }
    if state.exporting.swap(true, Ordering::AcqRel) {
        return Err("ya hay una exportación en curso".into());
    }
    let _guard = ExportGuard(Arc::clone(&state.exporting));
    let (project, base, rockola_path) = {
        let slot = lock_session(&state.rockola)?;
        let s = slot.as_ref().ok_or("no hay rockola abierta")?;
        (s.project.clone(), s.base_dir.clone(), s.path.clone())
    };
    let audio_path = rockola_resolve(&base, &project.audio.path);
    if !audio_path.exists() {
        return Err(format!(
            "no se encontró el audio maestro: {}",
            audio_path.display()
        ));
    }
    ensure_safe_session_output(std::path::Path::new(&out), &audio_path)?;
    if !rockola_path.is_empty()
        && same_output_path(
            std::path::Path::new(&out),
            std::path::Path::new(&rockola_path),
        )
    {
        return Err("el destino no puede ser el proyecto rockola".into());
    }
    let from_ms = (from_s * 1000.0) as i64;
    let to_ms = seconds
        .map(|s| from_ms + (s * 1000.0) as i64)
        .unwrap_or(project.audio.duration_ms)
        .min(project.audio.duration_ms);
    let fps = project.render.fps as u128;
    let frames_expected = ((to_ms - from_ms).max(0) as u128 * fps / 1000) as u64;
    let cancel = Arc::clone(&state.cancel);
    cancel.store(false, Ordering::Relaxed);
    let out_clone = out.clone();
    let handle = tauri::async_runtime::spawn_blocking(move || -> Result<ClipSummary, String> {
        let template = rockola_template(&project)?;
        let skin = Skin::embedded_for(&template.id);
        let images = rockola_read_images(&project, &base);
        let (seg_art, seg_photos, cue_images) = (images.artworks, images.photos, images.cues);
        let image_warnings = images.warnings;
        let app_progress = app.clone();
        let progress = move |done: u64, total: u64| {
            let _ = app_progress.emit("export-progress", Progress { done, total });
        };
        let job = kumbia_render::RockolaJob {
            audio: &audio_path,
            project: &project,
            template: &template,
            skin: &skin,
            segment_artworks: seg_art,
            segment_photos: seg_photos,
            cue_images,
            from_ms,
            to_ms,
            cancel: Some(&cancel),
            progress: Some(&progress),
            out: std::path::Path::new(&out_clone),
        };
        let stats = kumbia_render::render_rockola(&job).map_err(|e| e.to_string())?;
        let size_bytes = std::fs::metadata(&out_clone).map(|m| m.len()).unwrap_or(0);
        let mut warnings = stats.warnings.clone();
        warnings.extend(image_warnings);
        Ok(ClipSummary {
            out: out_clone,
            frames: stats.frames,
            frames_expected,
            elapsed_s: stats.elapsed_s,
            fps: stats.fps(),
            compose_ms: stats.compose_ms,
            write_ms: stats.write_ms,
            size_bytes,
            warnings,
        })
    });
    handle
        .await
        .map_err(|e| format!("el render se interrumpió: {e}"))?
}

/// Devuelve el fotograma del instante pedido como RGBA crudo (ver `raster_response`).
#[tauri::command]
async fn preview_frame(
    t_ms: i64,
    width: Option<u32>,
    end_ms: Option<i64>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<tauri::ipc::Response, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;

        // El instante llega por IPC y puede ser cualquier i64: sin acotarlo,
        // un valor extremo entraba a la aritmética de composición.
        let t_ms = t_ms.max(0);

        // La previsualización se ajusta al tamaño real que ocupa en pantalla: si el
        // usuario maximiza, se recompone a más resolución en vez de estirar un PNG
        // chico (que es lo que se veía borroso).
        if let Some(requested) = width {
            let requested = requested.clamp(320, 1920);
            if (requested as i64 - session.preview_width as i64).abs() > 80 {
                // Dos anchos cacheados (pausa/play): al alternar se
                // intercambian en vez de reconstruir el renderer entero en
                // cada transición. El que sale queda como respaldo; un
                // tercero distinto lo reemplaza (caché acotada a dos).
                let cached = session
                    .preview_alt
                    .take()
                    .filter(|(w, _)| (requested as i64 - *w as i64).abs() <= 80);
                if let Some((cached_width, cached_renderer)) = cached {
                    let old_width = session.preview_width;
                    let old_renderer = std::mem::replace(&mut session.preview, cached_renderer);
                    session.preview_alt = Some((old_width, old_renderer));
                    session.preview_width = cached_width;
                } else {
                    let fresh = build_preview(
                        &session.doc,
                        &session.template,
                        &session.info,
                        session.artwork.as_deref(),
                        session.badge.as_deref(),
                        session.logo.as_deref(),
                        &session.peaks,
                        &session.params,
                        &session.meta,
                        requested,
                    )?;
                    let old_width = session.preview_width;
                    let old_renderer = std::mem::replace(&mut session.preview, fresh);
                    session.preview_alt = Some((old_width, old_renderer));
                    session.preview_width = requested;
                }
            }
        }
        if let Some(end_ms) = end_ms {
            let vertical = session.template.format.height > session.template.format.width;
            let start = if vertical {
                end_ms.max(0) + 1_000
            } else {
                end_ms.max(0) - session.preview.end_screen_duration_ms()
            };
            session.preview.set_end_screen_start(start.max(0));
        }

        let raster = session.preview.compose(t_ms);
        Ok(raster_response(raster))
    })
    .await
    .map_err(|e| format!("no se pudo generar la vista previa: {e}"))?
}

/// Compone el fotograma actual con el logo en una posición provisional.
///
/// `x` e `y` son el centro normalizado del logo. Solo mueve el compositor en
/// memoria: el ajuste se persiste al soltar, cuando la ventana guarda el
/// proyecto con las nuevas coordenadas.
#[tauri::command]
async fn preview_wordmark(
    x: f32,
    y: f32,
    t_ms: i64,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<tauri::ipc::Response, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;
        if !session.preview.move_wordmark(x, y) {
            return Err("la plantilla no tiene logo para mover".into());
        }
        let raster = session.preview.compose(t_ms.max(0));
        Ok(raster_response(raster))
    })
    .await
    .map_err(|e| format!("no se pudo previsualizar el logo: {e}"))?
}

#[tauri::command]
async fn lyrics_state(state: State<'_, AppState>) -> Result<LyricsState, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<LyricsState, String> {
        let slot = lock_session(&session_lock)?;
        let session = slot.as_ref().ok_or("no hay canción abierta")?;
        Ok(lyrics_view(session))
    })
    .await
    .map_err(|e| format!("no se pudo leer la letra: {e}"))?
}

/// Convierte texto pegado (LRC o plano) en líneas editables.
#[tauri::command]
fn parse_lyrics_text(text: String) -> Vec<EditorLine> {
    lines_from_lrc(&text)
}

/// Propone un corte en dos líneas equilibrado (puntuación, conectores, centro).
#[tauri::command]
fn split_line_text(text: String) -> Option<(String, String)> {
    kumbia_core::lyrics::split_line(&text)
}

/// Calcula el plan de «Cerrar huecos» sin tocar el proyecto.
#[tauri::command]
fn plan_close_gaps(lines: Vec<EditorLine>) -> GapPlan {
    close_gaps(lines)
}

/// Guarda la letra manual, reconstruye la previsualización y persiste el sidecar.
#[tauri::command]
async fn apply_manual_lyrics(
    mut lines: Vec<EditorLine>,
    state: State<'_, AppState>,
) -> Result<LyricsState, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<LyricsState, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;

        for line in &mut lines {
            if let Some(start) = line.start_ms {
                line.start_ms = (start >= 0).then(|| start.clamp(0, session.info.duration_ms));
            }
            if let Some(end) = line.end_ms {
                line.end_ms = (end >= 0).then(|| end.clamp(0, session.info.duration_ms));
            }
            if matches!((line.start_ms, line.end_ms), (Some(start), Some(end)) if end <= start) {
                line.end_ms = None;
            }
            line.effective_end_ms = None;
        }
        let lrc = lrc_from_lines(&lines);
        session.manual_lrc = if lrc.trim().is_empty() {
            None
        } else {
            Some(lrc)
        };
        session.manual_lines = if has_lines(&lines) {
            Some(lines.clone())
        } else {
            None
        };
        let (source, selected) = select_lines(
            &session.tag_lines,
            &session.manual_lines,
            LyricsSource::Manual,
        );
        set_selected_lyrics(session, source, selected);
        refresh_preview(session)?;
        write_project(
            &session.audio,
            &session.meta,
            &session.params,
            session.fps,
            &session.format_profiles,
            session.manual_lrc.as_deref(),
            session.manual_lines.as_deref(),
            session.lyrics_source,
        )?;
        Ok(lyrics_view(session))
    })
    .await
    .map_err(|e| format!("no se pudo guardar la letra: {e}"))?
}

/// Cambia entre la letra del tag y la manual sin borrar ninguna de las dos.
#[tauri::command]
async fn set_lyrics_source(
    source: String,
    state: State<'_, AppState>,
) -> Result<LyricsState, String> {
    let preferred = match source.as_str() {
        "tag" => LyricsSource::Tag,
        "manual" => LyricsSource::Manual,
        other => return Err(format!("fuente de letra desconocida: {other}")),
    };
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<LyricsState, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;

        let lines = match preferred {
            LyricsSource::Tag if session.tag_lines.as_ref().is_some_and(|l| has_lines(l)) => {
                session.tag_lines.clone().unwrap_or_default()
            }
            LyricsSource::Manual if session.manual_lines.as_ref().is_some_and(|l| has_lines(l)) => {
                session.manual_lines.clone().unwrap_or_default()
            }
            LyricsSource::Tag => return Err("el audio no tiene letra en el tag".into()),
            LyricsSource::Manual => return Err("todavía no hay una letra manual".into()),
        };
        set_selected_lyrics(session, preferred, lines);
        refresh_preview(session)?;
        write_project(
            &session.audio,
            &session.meta,
            &session.params,
            session.fps,
            &session.format_profiles,
            session.manual_lrc.as_deref(),
            session.manual_lines.as_deref(),
            session.lyrics_source,
        )?;
        Ok(lyrics_view(session))
    })
    .await
    .map_err(|e| format!("no se pudo cambiar la letra: {e}"))?
}

#[tauri::command]
async fn read_lrc_file(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_text_bounded(std::path::Path::new(&path), MAX_LRC_BYTES, "el archivo LRC")
    })
    .await
    .map_err(|e| format!("no se pudo leer el LRC: {e}"))?
}

#[tauri::command]
async fn export_lrc(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let slot = lock_session(&session_lock)?;
        let session = slot.as_ref().ok_or("no hay canción abierta")?;
        if session.lyrics_text.trim().is_empty() {
            return Err("no hay letra para exportar".into());
        }
        ensure_safe_session_output(
            std::path::Path::new(&path),
            std::path::Path::new(&session.audio),
        )?;
        kumbia_render::atomic_write(std::path::Path::new(&path), session.lyrics_text.as_bytes())
            .map_err(|e| format!("no se pudo escribir «{path}»: {e}"))
    })
    .await
    .map_err(|e| format!("no se pudo exportar el LRC: {e}"))?
}

/// Escribe la letra y los tiempos en los tags del audio, con respaldo previo.
#[tauri::command]
async fn write_audio_tags(state: State<'_, AppState>) -> Result<TagSaveResult, String> {
    if state.exporting.load(Ordering::Acquire) {
        return Err("no se puede escribir el audio mientras se exporta".into());
    }
    let session_lock = Arc::clone(&state.session);
    let writing_audio = Arc::clone(&state.writing_audio);
    let exporting_flag = Arc::clone(&state.exporting);
    tauri::async_runtime::spawn_blocking(move || -> Result<TagSaveResult, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;
        // Con el lock tomado: si un export arrancó tras el primer chequeo,
        // la exportación ya fijó su bandera y aquí no se escribe. La marca
        // `writing_audio` le dice a export_clip, bajo el mismo lock, que no
        // empiece mientras esta escritura está en curso.
        if writing_audio.swap(true, Ordering::AcqRel) {
            return Err("ya hay una escritura del audio en curso".into());
        }
        let _writing_guard = WritingGuard(Arc::clone(&writing_audio));
        if exporting_flag.load(Ordering::Acquire) {
            return Err("no se puede escribir el audio mientras se exporta".into());
        }

        if !has_lines(&session.lyrics_lines) {
            return Err("no hay letra para escribir".into());
        }
        let synced = session
            .lyrics_lines
            .iter()
            .any(|line| !line.blank && line.start_ms.is_some());
        if !synced {
            return Err("marca al menos una línea antes de guardar en el audio".into());
        }

        // El JSON del audio guarda también los fines efectivos, no solo los
        // manuales: así el archivo conserva lo que se ve en pantalla.
        let lines = with_effective_ends(session.lyrics_lines.clone(), &session.doc);
        let lrc = lrc_from_lines(&lines);
        let json = serde_json::to_string(&lines).map_err(|e| e.to_string())?;
        let backup = kumbia_tags::FileStore
            .write_editor_tags(
                std::path::Path::new(&session.audio),
                &lrc,
                Some(&json),
                &backups_dir(),
            )
            .map_err(|e| e.to_string())?;

        session.tag_lrc = Some(lrc);
        session.tag_lines = Some(lines.clone());
        set_selected_lyrics(session, LyricsSource::Tag, lines);
        // El audio ya se escribió y tiene respaldo: un fallo posterior se
        // informa como aviso, no como error, para no perder el respaldo ni
        // hacer creer que el archivo no cambió.
        let mut warnings = Vec::new();
        if let Err(e) = refresh_preview(session) {
            warnings.push(format!(
                "El audio se actualizó, pero la vista previa no se pudo reconstruir: {e}"
            ));
        }
        if let Err(e) = write_project(
            &session.audio,
            &session.meta,
            &session.params,
            session.fps,
            &session.format_profiles,
            session.manual_lrc.as_deref(),
            session.manual_lines.as_deref(),
            session.lyrics_source,
        ) {
            warnings.push(format!(
                "El audio se actualizó, pero no se pudo guardar el proyecto de la canción: {e}"
            ));
        }

        Ok(TagSaveResult {
            state: lyrics_view(session),
            backup: backup.display().to_string(),
            audio_changed: true,
            warnings,
        })
    })
    .await
    .map_err(|e| format!("no se pudo escribir la letra en el audio: {e}"))?
}

/// Borra todos los tiempos de la letra activa y, si los tiene, del audio.
///
/// Conserva el texto, los separadores y el resto de los metadatos. La copia que
/// no está activa (tag o sidecar) no se toca salvo que sea el propio audio, que
/// se limpia cuando tiene marcas de tiempo.
#[tauri::command]
async fn clear_lyrics_timestamps(state: State<'_, AppState>) -> Result<TagSaveResult, String> {
    if state.exporting.load(Ordering::Acquire) {
        return Err("no se puede escribir el audio mientras se exporta".into());
    }
    let session_lock = Arc::clone(&state.session);
    let writing_audio = Arc::clone(&state.writing_audio);
    let exporting_flag = Arc::clone(&state.exporting);
    tauri::async_runtime::spawn_blocking(move || -> Result<TagSaveResult, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;
        if writing_audio.swap(true, Ordering::AcqRel) {
            return Err("ya hay una escritura del audio en curso".into());
        }
        let _writing_guard = WritingGuard(Arc::clone(&writing_audio));
        if exporting_flag.load(Ordering::Acquire) {
            return Err("no se puede escribir el audio mientras se exporta".into());
        }

        let (backup, audio_cleared) = match kumbia_tags::FileStore
            .clear_editor_timestamps(std::path::Path::new(&session.audio), &backups_dir())
        {
            Ok(backup) => (Some(backup), true),
            Err(kumbia_tags::TagsError::NoLyrics | kumbia_tags::TagsError::NoTimestamps) => {
                (None, false)
            }
            Err(e) => return Err(e.to_string()),
        };

        let mut warnings = Vec::new();
        if audio_cleared {
            match kumbia_tags::FileStore.read(std::path::Path::new(&session.audio)) {
                Ok(info) => {
                    session.info.lrc = info.lrc.clone();
                    session.info.sync_json = None;
                    session.tag_lrc = info.lrc.clone().filter(|text| !text.trim().is_empty());
                    session.tag_lines = session
                        .tag_lrc
                        .as_deref()
                        .map(lines_from_lrc)
                        .filter(|lines| has_lines(lines));
                }
                Err(e) => {
                    session.info.lrc = None;
                    session.info.sync_json = None;
                    session.tag_lrc = None;
                    session.tag_lines = None;
                    warnings.push(format!(
                        "El audio se actualizó con respaldo {}, pero no se pudieron releer sus etiquetas: {e}",
                        backup
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default()
                    ));
                }
            }
        }

        let plain = without_times(&session.lyrics_lines);
        let plain_lrc = lrc_from_lines(&plain);
        match session.lyrics_source {
            LyricsSource::Manual => {
                session.manual_lrc = (!plain_lrc.trim().is_empty()).then_some(plain_lrc);
                session.manual_lines = has_lines(&plain).then(|| plain.clone());
                set_selected_lyrics(session, LyricsSource::Manual, plain);
            }
            LyricsSource::Tag => {
                session.tag_lrc = (!plain_lrc.trim().is_empty()).then_some(plain_lrc);
                session.tag_lines = has_lines(&plain).then(|| plain.clone());
                set_selected_lyrics(session, LyricsSource::Tag, plain);
            }
        }
        if let Err(e) = refresh_preview(session) {
            warnings.push(format!(
                "El audio se actualizó, pero la vista previa no se pudo reconstruir: {e}"
            ));
        }
        if let Err(e) = write_project(
            &session.audio,
            &session.meta,
            &session.params,
            session.fps,
            &session.format_profiles,
            session.manual_lrc.as_deref(),
            session.manual_lines.as_deref(),
            session.lyrics_source,
        ) {
            warnings.push(format!(
                "El audio se actualizó, pero no se pudo guardar el proyecto de la canción: {e}"
            ));
        }

        Ok(TagSaveResult {
            state: lyrics_view(session),
            backup: backup
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            audio_changed: audio_cleared,
            warnings,
        })
    })
    .await
    .map_err(|e| format!("no se pudieron borrar los tiempos del audio: {e}"))?
}

/// Reconstruye la previsualización con parámetros nuevos y guarda el proyecto.
#[tauri::command]
async fn apply_params(
    params: Params,
    meta: Meta,
    fps: u32,
    format_profiles: FormatProfiles,
    state: State<'_, AppState>,
) -> Result<ApplyResult, String> {
    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<ApplyResult, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;

        let mut params = params;
        normalize_params(&mut params);

        let template = parse_template(&params)?;
        reset_removed_lyric_params(&mut params, &template);

        // La portada activa puede ser la elegida a mano o la del audio. Se
        // resuelve antes de reconstruir el compositor para que el export use
        // exactamente la misma imagen que el preview.
        let (artwork, artwork_warning) = resolve_song_artwork(
            params.artwork_path.as_deref(),
            session.info.artwork.as_deref(),
            params.artwork_none,
        );
        if artwork_warning.is_some() {
            params.artwork_path = None;
        }

        // La insignia del disco se resuelve aparte: si no hay imagen propia,
        // usa la portada embebida; si tampoco hay, la familia no dibuja disco.
        let (badge, badge_warning) = resolve_artwork(
            params.badge_path.as_deref(),
            session.info.artwork.as_deref(),
        );
        if badge_warning.is_some() {
            params.badge_path = None;
        }
        let (logo, logo_warning) = resolve_editorial_logo(params.editorial_logo_path.as_deref());
        if logo_warning.is_some() {
            params.editorial_logo_path = None;
        }

        let preview = build_preview(
            &session.doc,
            &template,
            &session.info,
            artwork.as_deref(),
            badge.as_deref(),
            logo.as_deref(),
            &session.peaks,
            &params,
            &meta,
            session.preview_width,
        )?;

        // El fps llega por IPC y del sidecar: solo se aceptan los valores que
        // la ventana ofrece; cualquier otro vuelve al de fábrica.
        let fps = normalize_fps(fps);
        let format_profiles = ensure_format_profiles(&params, fps, format_profiles);

        // Persistir antes de tocar la sesión: si el disco falla, la ventana
        // sigue con el estado anterior.
        write_project(
            &session.audio,
            &meta,
            &params,
            fps,
            &format_profiles,
            session.manual_lrc.as_deref(),
            session.manual_lines.as_deref(),
            session.lyrics_source,
        )?;

        // La ventana necesita el rectángulo real del logo para colocar el
        // recuadro: si cambia el formato, la plantilla o la escala, no puede
        // seguir usando el rectángulo del diseño anterior.
        let wordmark = preview
            .wordmark_box()
            .map(|(x, y, w, h)| RegionBox { x, y, w, h })
            .or_else(|| {
                template.region("wordmark").copied().map(|r| RegionBox {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                })
            })
            .unwrap_or(RegionBox {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            });

        session.template = template;
        session.artwork = artwork;
        session.badge = badge;
        session.logo = logo;
        session.preview = preview;
        session.preview_alt = None;
        session.params = params.clone();
        session.meta = meta;
        session.fps = fps;
        session.format_profiles = format_profiles.clone();

        let warnings = artwork_warning
            .into_iter()
            .chain(badge_warning)
            .chain(logo_warning)
            .collect();
        Ok(ApplyResult {
            wordmark,
            warnings,
            params,
            format_profiles,
        })
    })
    .await
    .map_err(|e| format!("no se pudieron aplicar los parámetros: {e}"))?
}

/// Vuelve la canción abierta a los valores de fábrica de su plantilla.
///
/// Conserva canción, letra, formato y diseño; reinicia estilos, ficha, portada,
/// encuadre, fps y la posición manual del logo de esa plantilla. Los metadatos
/// vuelven a los tags del audio.
fn reset_session_project(session: &mut Session) -> Result<ResetResult, String> {
    let format = session.params.format.clone();
    let params = default_params_for(&session.template, &format);
    let fps = default_fps();
    let meta = session.info.meta();
    let (artwork, artwork_warning) = resolve_artwork(None, session.info.artwork.as_deref());
    let (badge, badge_warning) = resolve_artwork(None, session.info.artwork.as_deref());
    let (logo, logo_warning) = resolve_editorial_logo(None);
    let template = parse_template(&params)?;
    let format_profiles = ensure_format_profiles(&params, fps, FormatProfiles::new());

    session.template = template;
    session.artwork = artwork;
    session.badge = badge;
    session.logo = logo;
    session.params = params.clone();
    session.meta = meta.clone();
    session.fps = fps;
    session.format_profiles = format_profiles.clone();
    session.preview = build_preview(
        &session.doc,
        &session.template,
        &session.info,
        session.artwork.as_deref(),
        session.badge.as_deref(),
        session.logo.as_deref(),
        &session.peaks,
        &params,
        &meta,
        session.preview_width,
    )?;
    session.preview_alt = None;
    write_project(
        &session.audio,
        &meta,
        &params,
        fps,
        &format_profiles,
        session.manual_lrc.as_deref(),
        session.manual_lines.as_deref(),
        session.lyrics_source,
    )?;

    Ok(ResetResult {
        meta,
        params,
        fps,
        format_profiles,
        has_audio_cover: session.artwork.is_some(),
        has_badge: session.badge.is_some(),
        wordmark: session
            .preview
            .wordmark_box()
            .map(|(x, y, w, h)| RegionBox { x, y, w, h })
            .or_else(|| {
                session
                    .template
                    .region("wordmark")
                    .or_else(|| session.template.region("logo"))
                    .copied()
                    .map(|r| RegionBox {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    })
            })
            .unwrap_or(RegionBox {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            }),
        warnings: artwork_warning
            .into_iter()
            .chain(badge_warning)
            .chain(logo_warning)
            .collect(),
    })
}

#[tauri::command]
async fn reset_project(state: State<'_, AppState>) -> Result<ResetResult, String> {
    if state.exporting.load(Ordering::Acquire) {
        return Err("no se puede restablecer mientras se exporta".into());
    }

    let session_lock = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || -> Result<ResetResult, String> {
        let mut slot = lock_session(&session_lock)?;
        let session = slot.as_mut().ok_or("no hay canción abierta")?;
        let template_id = resolve_template_id(&session.params).to_string();

        // El logo movido es global por plantilla: se borra solo el de esta, para
        // que el reinicio de una canción no altere diseños que no se están viendo.
        if let Err(e) = overrides::update(|map| map.remove(&template_id).is_some()) {
            return Err(format!("no se pudo restablecer el logo: {e}"));
        }
        reset_session_project(session)
    })
    .await
    .map_err(|e| format!("no se pudieron restablecer los valores: {e}"))?
}

/// Restaura la canción abierta desde su respaldo guardado en los datos de la app.
///
/// La sesión no se toca aquí: el frontend vuelve a abrir el archivo con el
/// flujo normal, que reconstruye todo desde el audio restaurado.
#[tauri::command]
async fn restore_audio_backup(state: State<'_, AppState>) -> Result<(), String> {
    if state.exporting.load(Ordering::Acquire) {
        return Err("no se puede restaurar el respaldo mientras se exporta".into());
    }
    let session_lock = Arc::clone(&state.session);
    let writing_audio = Arc::clone(&state.writing_audio);
    let exporting_flag = Arc::clone(&state.exporting);
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let slot = lock_session(&session_lock)?;
        let session = slot.as_ref().ok_or("no hay canción abierta")?;
        if writing_audio.swap(true, Ordering::AcqRel) {
            return Err("ya hay una escritura del audio en curso".into());
        }
        let _writing_guard = WritingGuard(Arc::clone(&writing_audio));
        if exporting_flag.load(Ordering::Acquire) {
            return Err("no se puede restaurar el respaldo mientras se exporta".into());
        }
        kumbia_tags::FileStore
            .restore_backup(std::path::Path::new(&session.audio), &backups_dir())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("no se pudo restaurar el respaldo: {e}"))?
}

#[tauri::command]
async fn export_clip(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    from_s: f64,
    seconds: f64,
    out: String,
) -> Result<ClipSummary, String> {
    if !from_s.is_finite() || from_s < 0.0 {
        return Err("el inicio del clip no puede ser negativo".into());
    }
    if !seconds.is_finite() || seconds <= 0.0 || seconds > 3600.0 {
        return Err("la duración del clip debe estar entre 0 y 3600 segundos".into());
    }
    if state.exporting.swap(true, Ordering::AcqRel) {
        return Err("ya hay una exportación en curso".into());
    }
    let _guard = ExportGuard(Arc::clone(&state.exporting));

    // Se copia lo necesario y se suelta el candado: un render de minutos no debe
    // bloquear la previsualización.
    let (audio, doc, mut template, info, meta, params, fps, artwork, badge, logo, peaks) = {
        let slot = lock_session(&state.session)?;
        let s = slot.as_ref().ok_or("no hay canción abierta")?;
        // Con el lock tomado: si una escritura de tags está en curso, no se
        // empieza un render que leería el audio a medio reescribir.
        if state.writing_audio.load(Ordering::Acquire) {
            return Err("la canción se está escribiendo en el audio; espera a que termine".into());
        }
        // El volumen del reproductor de la ventana no entra aquí: el MP4 usa
        // siempre el audio original del archivo, sin atenuaciones de edición.
        (
            s.audio.clone(),
            s.doc.clone(),
            s.template.clone(),
            s.info.clone(),
            s.meta.clone(),
            s.params.clone(),
            s.fps,
            s.artwork.clone(),
            s.badge.clone(),
            s.logo.clone(),
            s.peaks.clone(),
        )
    };

    ensure_safe_session_output(std::path::Path::new(&out), std::path::Path::new(&audio))?;

    // Las elecciones del usuario pisan los valores por defecto del manifiesto.
    // El preview usa el mismo helper, así que ambos resuelven igual.
    apply_ui_params(&mut template, &params);

    // El fps de exportación es fijo: 60. Se normaliza también acá por si la
    // sesión venía de un proyecto viejo con 30 fps.
    let fps = normalize_fps(fps);
    let from_ms = (from_s * 1000.0) as i64;
    let to_ms = from_ms + (seconds * 1000.0) as i64;
    let look = kumbia_render::manifest_look(&template);
    let appended_end = params.format == "vertical" && look.end_screen.enabled;
    let render_to_ms = if appended_end {
        to_ms + 1_000 + look.end_screen.duration_ms
    } else {
        to_ms
    };
    let frames_expected = ((render_to_ms - from_ms) as u128 * fps as u128 / 1000) as u64;

    let cancel = Arc::clone(&state.cancel);
    cancel.store(false, Ordering::Relaxed);

    let out_clone = out.clone();
    let handle = tauri::async_runtime::spawn_blocking(move || -> Result<ClipSummary, String> {
        let skin = Skin::embedded_for(&template.id);
        let spec = export_spec(&params.format, fps);

        let job = kumbia_render::RenderJob {
            audio: std::path::Path::new(&audio),
            lyrics: &doc,
            template: &template,
            spec,
            audio_duration_ms: info.duration_ms,
            from_ms,
            to_ms,
            bpm: meta.bpm.or(info.bpm),
            meta: &meta,
            artwork: artwork.as_deref(),
            badge: badge.as_deref(),
            logo: logo.as_deref(),
            // La onda de la sesión (analizada al abrir) evita re-demuxar el
            // audio entero en cada exportación. Vacía = no se pudo analizar.
            peaks: if peaks.is_empty() { None } else { Some(&peaks) },
            skin: &skin,
            cancel: Some(&cancel),
            progress: Some(&|done, total| {
                let _ = app.emit("export-progress", Progress { done, total });
            }),
            out: std::path::Path::new(&out),
        };

        let stats = kumbia_render::render(&job).map_err(|e| e.to_string())?;
        let size_bytes = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);

        Ok(ClipSummary {
            out: out_clone,
            frames: stats.frames,
            frames_expected,
            elapsed_s: stats.elapsed_s,
            fps: stats.fps(),
            compose_ms: stats.compose_ms,
            write_ms: stats.write_ms,
            size_bytes,
            warnings: stats.warnings,
        })
    });

    handle
        .await
        .map_err(|e| format!("el render se interrumpió: {e}"))?
}

#[tauri::command]
fn cancel_export(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::Relaxed);
}

/// Abre con el sistema un archivo recién exportado por la ventana.
///
/// No usa el comando del plugin `opener` porque su scope de rutas no admite el
/// destino elegido en el diálogo de guardado; aquí solo se acepta un archivo
/// existente.
#[tauri::command]
fn open_exported_file(path: String) -> Result<(), String> {
    let file = std::path::Path::new(&path);
    if !file.is_file() {
        return Err("el archivo exportado ya no existe".into());
    }
    tauri_plugin_opener::open_path(file, None::<&str>)
        .map_err(|e| format!("no se pudo abrir el archivo: {e}"))
}

/// Comprobación mínima del entorno antes de dejar exportar.
#[derive(Serialize)]
struct SystemReport {
    ffmpeg: bool,
    version: Option<String>,
}

#[tauri::command]
fn list_templates() -> Vec<kumbia_render::TemplateOption> {
    kumbia_render::template_catalog()
}

/// Plantillas elegibles para el formato Rockola, en el orden del catálogo.
#[tauri::command]
fn list_rockola_templates() -> Vec<kumbia_render::RockolaTemplateOption> {
    kumbia_render::rockola_template_catalog()
}

/// Devuelve las familias declaradas en `templates/familias/`: identidad y
/// menús que la ventana renderiza sin familias escritas en su código.
#[tauri::command]
fn list_families() -> Vec<kumbia_render::FamilySpec> {
    kumbia_render::family_specs()
}

/// Devuelve los videos del cierre para que la ventana los muestre en preview.
#[tauri::command]
fn end_screen_video(kind: String) -> Result<tauri::ipc::Response, String> {
    let bytes = match kind.as_str() {
        "subscribe" => kumbia_render::end_screen_assets::SUBSCRIBE_WEBM,
        "tiktok" => kumbia_render::end_screen_assets::TIKTOK_MP4,
        other => return Err(format!("video de cierre desconocido: {other}")),
    };
    Ok(tauri::ipc::Response::new(bytes.to_vec()))
}

#[tauri::command]
fn list_editorial_palettes() -> &'static [kumbia_render::EditorialPalette] {
    kumbia_render::editorial_palettes()
}

#[tauri::command]
async fn list_fonts() -> Result<kumbia_render::FontCatalog, String> {
    tauri::async_runtime::spawn_blocking(kumbia_render::font_catalog)
        .await
        .map_err(|e| format!("no se pudieron listar las fuentes: {e}"))
}

#[tauri::command]
async fn system_check() -> SystemReport {
    tauri::async_runtime::spawn_blocking(|| match ffmpeg_version(&kumbia_render::ffmpeg_binary()) {
        Some(version) => SystemReport {
            ffmpeg: true,
            version: Some(version),
        },
        None => SystemReport {
            ffmpeg: false,
            version: None,
        },
    })
    .await
    .unwrap_or(SystemReport {
        ffmpeg: false,
        version: None,
    })
}

/// Versión y URL fijas del FFmpeg que descarga la app.
///
/// La huella SHA-256 evita que un espejo comprometido o una descarga parcial
/// se conviertan en el binario que ejecuta el usuario. Para actualizar FFmpeg
/// hay que cambiar las tres constantes y verificar el nuevo paquete.
const FFMPEG_URL: &str = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-09-12-43/ffmpeg-N-129746-g840e827cc0-win64-gpl.zip";
const FFMPEG_SHA256: &str = "f1bfd24b6396e5a0ca00d2eb6740aee2d742a63dd10b7e96eb193be449bb2d78";
const FFMPEG_INSTALL_SCRIPT: &str = include_str!("../install/install-ffmpeg.ps1");

/// Progreso de la descarga de FFmpeg que consume la ventana.
#[derive(Clone, Serialize)]
struct FfmpegInstallProgress {
    phase: String,
    percent: u8,
    message: String,
}

fn ffmpeg_version(path: &std::path::Path) -> Option<String> {
    let mut command = Command::new(path);
    command.arg("-version");
    kumbia_render::hide_console_window(&mut command);
    let out = command.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(str::to_string)
}

fn emit_ffmpeg_progress(
    app: &tauri::AppHandle,
    phase: &str,
    percent: u8,
    message: impl Into<String>,
) {
    let _ = app.emit(
        "ffmpeg-install",
        FfmpegInstallProgress {
            phase: phase.to_string(),
            percent,
            message: message.into(),
        },
    );
}

fn install_ffmpeg_blocking(app: &tauri::AppHandle) -> Result<SystemReport, String> {
    let destination = kumbia_render::managed_ffmpeg_path()
        .ok_or("no se pudo resolver la carpeta de datos del usuario (LOCALAPPDATA)")?;
    // Si ya está instalado y funciona, reinstalar solo cuesta tiempo.
    if let Some(version) = ffmpeg_version(&destination) {
        emit_ffmpeg_progress(app, "ready", 100, "FFmpeg ya está instalado.");
        return Ok(SystemReport {
            ffmpeg: true,
            version: Some(version),
        });
    }

    let dir = destination
        .parent()
        .ok_or("la ruta de FFmpeg no tiene carpeta padre")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("no se pudo crear {dir:?}: {e}"))?;
    let script = dir.join("install-ffmpeg.ps1");
    std::fs::write(&script, FFMPEG_INSTALL_SCRIPT)
        .map_err(|e| format!("no se pudo escribir el instalador: {e}"))?;

    emit_ffmpeg_progress(app, "downloading", 0, "Descargando FFmpeg…");
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .arg("-Destination")
        .arg(&destination)
        .arg("-Url")
        .arg(FFMPEG_URL)
        .arg("-Sha256")
        .arg(FFMPEG_SHA256)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    kumbia_render::hide_console_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| format!("no se pudo iniciar PowerShell: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or("PowerShell no expuso su salida")?;
    let stderr_reader = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });
    let mut reader = BufReader::new(stdout);
    let mut buffer = Vec::new();
    let mut percent = 0u8;
    let mut phase = String::from("downloading");
    let mut error: Option<String> = None;
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                // Tolerante a bytes no UTF-8: PowerShell puede emitir el
                // mensaje en la codepage local.
                let raw = String::from_utf8_lossy(&buffer);
                let line = raw.trim_end_matches(['\r', '\n']);
                if let Some(value) = line.strip_prefix("PROGRESS ") {
                    percent = value.trim().parse::<u8>().unwrap_or(percent).min(100);
                    let message = if phase == "downloading" {
                        "Descargando FFmpeg…"
                    } else {
                        "Preparando FFmpeg…"
                    };
                    emit_ffmpeg_progress(app, &phase, percent, message);
                } else if let Some(message) = line.strip_prefix("PHASE ") {
                    phase = match message {
                        "Verificando descarga" => "verifying",
                        "Extrayendo FFmpeg" => "extracting",
                        "Comprobando FFmpeg" => "checking",
                        _ => "downloading",
                    }
                    .to_string();
                    emit_ffmpeg_progress(app, &phase, percent, message);
                } else if let Some(message) = line.strip_prefix("ERROR ") {
                    error = Some(message.to_string());
                }
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(handle) = stderr_reader {
                    let _ = handle.join();
                }
                return Err(format!("no se pudo leer la descarga: {e}"));
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("no se pudo esperar a PowerShell: {e}"))?;
    let stderr_text = stderr_reader
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if status.success() {
        if let Some(version) = ffmpeg_version(&destination) {
            emit_ffmpeg_progress(app, "ready", 100, "FFmpeg instalado.");
            return Ok(SystemReport {
                ffmpeg: true,
                version: Some(version),
            });
        }
    }
    if let Some(error) = error {
        return Err(error);
    }
    let detail = stderr_text.trim();
    Err(if detail.is_empty() {
        "No se pudo instalar FFmpeg.".to_string()
    } else {
        format!("No se pudo instalar FFmpeg: {detail}")
    })
}

/// Descarga FFmpeg a los datos del usuario. La usa tanto el aviso de arranque
/// como el reintento manual.
#[tauri::command]
async fn install_ffmpeg(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<SystemReport, String> {
    let busy = Arc::clone(&state.installing_ffmpeg);
    if busy.swap(true, Ordering::AcqRel) {
        return Err("Ya hay una instalación de FFmpeg en curso.".into());
    }
    let guard = FfmpegInstallGuard(busy);
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        install_ffmpeg_blocking(&app)
    })
    .await
    .map_err(|e| format!("la instalación se interrumpió: {e}"))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            open_audio,
            preview_frame,
            preview_wordmark,
            lyrics_state,
            parse_lyrics_text,
            split_line_text,
            plan_close_gaps,
            apply_manual_lyrics,
            set_lyrics_source,
            read_lrc_file,
            export_lrc,
            write_audio_tags,
            clear_lyrics_timestamps,
            restore_audio_backup,
            apply_params,
            reset_project,
            export_clip,
            cancel_export,
            open_exported_file,
            load_rockola_project,
            new_rockola_project,
            save_rockola_project,
            set_rockola_template,
            rockola_preview_frame,
            export_rockola,
            list_templates,
            list_rockola_templates,
            list_families,
            end_screen_video,
            list_editorial_palettes,
            list_fonts,
            clear_wordmark,
            system_check,
            install_ffmpeg
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar la aplicación");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_line(text: &str, start: Option<i64>, end: Option<i64>) -> EditorLine {
        EditorLine {
            text: text.into(),
            start_ms: start,
            end_ms: end,
            effective_end_ms: None,
            blank: false,
        }
    }

    fn separator() -> EditorLine {
        EditorLine {
            text: String::new(),
            start_ms: None,
            end_ms: None,
            effective_end_ms: None,
            blank: true,
        }
    }

    fn note_separator(start: Option<i64>, end: Option<i64>) -> EditorLine {
        EditorLine {
            text: "♪".into(),
            start_ms: start,
            end_ms: end,
            effective_end_ms: None,
            blank: true,
        }
    }

    fn audio_info(title: Option<&str>) -> AudioInfo {
        AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: title.map(str::to_string),
            artist: None,
        }
    }

    #[test]
    fn cierra_huecos_deriva_inicios_en_cadena() {
        let plan = close_gaps(vec![
            text_line("A", Some(0), Some(1_000)),
            text_line("B", None, Some(2_000)),
            text_line("C", None, Some(3_000)),
        ]);
        assert_eq!(plan.lines[0].start_ms, Some(0));
        assert_eq!(plan.lines[1].start_ms, Some(1_020));
        assert_eq!(plan.lines[2].start_ms, Some(2_020));
        assert!(plan.unresolved.is_empty());
    }

    #[test]
    fn la_primera_linea_sin_inicio_no_inventa_cero() {
        let plan = close_gaps(vec![text_line("A", None, Some(500))]);
        assert_eq!(plan.lines[0].start_ms, None);
        assert_eq!(plan.unresolved, vec![0]);
    }

    #[test]
    fn cierra_huecos_aunque_la_primera_linea_no_tenga_inicio() {
        let plan = close_gaps(vec![
            text_line("A", None, Some(1_000)),
            text_line("B", None, Some(2_000)),
            text_line("C", None, Some(3_000)),
        ]);
        // La primera línea queda como está; la cadena arranca desde su final.
        assert_eq!(plan.lines[0].start_ms, None);
        assert_eq!(plan.lines[1].start_ms, Some(1_020));
        assert_eq!(plan.lines[2].start_ms, Some(2_020));
        assert_eq!(plan.unresolved, vec![0]);
    }

    #[test]
    fn conserva_un_inicio_existente() {
        let plan = close_gaps(vec![
            text_line("A", Some(100), Some(500)),
            text_line("B", Some(700), None),
        ]);
        assert_eq!(plan.lines[1].start_ms, Some(700));
        assert_eq!(plan.lines[0].end_ms, Some(680));
    }

    #[test]
    fn estira_el_final_para_cerrar_un_hueco_pequeno() {
        let plan = close_gaps(vec![
            text_line("A", Some(100), Some(1_000)),
            text_line("B", Some(1_500), None),
        ]);
        assert_eq!(plan.lines[0].end_ms, Some(1_480));
        assert!(plan
            .changes
            .iter()
            .any(|change| change.target == "end" && change.to == 1_480));
    }

    #[test]
    fn no_toca_un_hueco_grande() {
        let plan = close_gaps(vec![
            text_line("A", Some(100), Some(1_000)),
            text_line("B", Some(3_000), None),
        ]);
        assert_eq!(plan.lines[0].end_ms, Some(1_000));
        assert_eq!(plan.large_gaps, vec![1]);
    }

    #[test]
    fn no_deriva_un_inicio_posterior_al_final_de_su_linea() {
        let plan = close_gaps(vec![
            text_line("A", Some(100), Some(1_000)),
            text_line("B", None, Some(1_010)),
        ]);
        assert_eq!(plan.lines[1].start_ms, None);
        assert_eq!(plan.unresolved, vec![1]);
    }

    #[test]
    fn informa_lineas_con_final_sin_inicio() {
        let plan = close_gaps(vec![text_line("A", None, Some(0))]);
        assert_eq!(plan.lines[0].start_ms, None);
        assert_eq!(plan.unresolved, vec![0]);
    }

    #[test]
    fn el_plan_no_muta_la_entrada() {
        let original = vec![
            text_line("A", None, Some(1_000)),
            text_line("B", None, Some(2_000)),
        ];
        let copy = original.clone();
        let _ = close_gaps(original.clone());
        assert_eq!(original, copy);
    }

    #[test]
    fn ignora_separadores_y_lineas_vacias() {
        let plan = close_gaps(vec![
            text_line("A", None, Some(1_000)),
            separator(),
            text_line("B", None, Some(2_000)),
        ]);
        assert_eq!(plan.lines[2].start_ms, Some(1_020));
        assert_eq!(plan.lines[1].start_ms, None);
    }

    #[test]
    fn redondea_con_la_precision_real_en_milisegundos() {
        let plan = close_gaps(vec![
            text_line("A", None, Some(1_234)),
            text_line("B", None, Some(2_000)),
        ]);
        assert_eq!(plan.lines[1].start_ms, Some(1_254));
    }

    #[test]
    fn el_marcador_instrumental_no_rompe_la_cadena() {
        let plan = close_gaps(vec![
            text_line("A", None, Some(1_000)),
            text_line("♪", None, Some(2_000)),
            text_line("B", None, Some(3_000)),
        ]);
        assert_eq!(plan.lines[1].start_ms, Some(1_020));
        assert_eq!(plan.lines[2].start_ms, Some(2_020));
    }

    #[test]
    fn la_nota_instrumental_se_convierte_en_cue_instrumental() {
        let lines = vec![text_line("♪", Some(1_000), None)];
        let doc = doc_from_lines(&lines);
        assert_eq!(doc.stanzas[0][0].kind, kumbia_core::CueKind::Instrumental);
    }

    #[test]
    fn borrar_tiempos_conserva_texto_y_separadores() {
        let lines = vec![
            text_line("A", Some(1_000), Some(2_000)),
            note_separator(Some(3_000), Some(4_000)),
            separator(),
            text_line("B", Some(5_000), None),
        ];
        let plain = without_times(&lines);
        assert!(plain.iter().all(|line| line.start_ms.is_none()));
        assert!(plain.iter().all(|line| line.end_ms.is_none()));
        assert!(plain.iter().all(|line| line.effective_end_ms.is_none()));
        assert_eq!(plain[0].text, "A");
        assert!(plain[1].blank);
        assert_eq!(plain[1].text, "♪");
        assert!(plain[2].blank);
        assert_eq!(plain[3].text, "B");
        let lrc = lrc_from_lines(&plain);
        assert!(!lrc.contains('['), "el LRC no debe conservar tiempos");
    }

    #[test]
    fn borrar_tiempos_no_muta_la_entrada() {
        let lines = vec![text_line("A", Some(1_000), Some(2_000))];
        let copy = lines.clone();
        let _ = without_times(&lines);
        assert_eq!(lines, copy);
    }

    #[test]
    fn la_nota_separadora_es_nota_y_frontera_de_estrofa() {
        let lines = vec![
            text_line("A", Some(1_000), Some(1_500)),
            note_separator(Some(2_000), None),
            text_line("B", Some(3_000), None),
        ];
        let doc = doc_from_lines(&lines);
        assert_eq!(doc.stanzas.len(), 2);
        assert_eq!(doc.stanzas[0].len(), 2);
        assert_eq!(doc.stanzas[0][1].kind, kumbia_core::CueKind::Instrumental);
        assert_eq!(doc.stanzas[1][0].text, "B");
    }

    #[test]
    fn el_lrc_de_una_nota_separadora_hace_ida_y_vuelta() {
        let lines = vec![
            text_line("A", Some(1_000), Some(1_500)),
            note_separator(Some(2_000), None),
            text_line("B", Some(3_000), None),
        ];
        let lrc = lrc_from_lines(&lines);
        assert!(lrc.contains("[00:02.00] ♪"));
        let roundtrip = lines_from_lrc(&lrc);
        assert_eq!(roundtrip.len(), 3);
        assert!(roundtrip[1].blank);
        assert_eq!(roundtrip[1].text, "♪");
        assert_eq!(roundtrip[1].start_ms, Some(2_000));
        assert_eq!(roundtrip[2].text, "B");
    }

    #[test]
    fn la_nota_separadora_participa_del_cierre_de_huecos() {
        let plan = close_gaps(vec![
            text_line("A", Some(0), Some(1_000)),
            note_separator(None, Some(2_000)),
            text_line("B", None, Some(3_000)),
        ]);
        assert_eq!(plan.lines[1].start_ms, Some(1_020));
        assert_eq!(plan.lines[2].start_ms, Some(2_020));
        assert!(plan.unresolved.is_empty());
    }

    #[test]
    fn plantillas_embebidas_son_validas_y_tienen_su_piel() {
        for item in kumbia_render::template_catalog() {
            let params = Params {
                template: Some(item.id.clone()),
                format: item.format.clone(),
                ..Params::default()
            };
            let t = parse_template(&params).expect("la plantilla debe parsear");
            assert!(t.validate().is_ok());
            let expected_h = if item.format == "vertical" {
                "1920"
            } else {
                "1080"
            };
            assert!(
                Skin::embedded_for(&t.id).board_svg.contains(expected_h),
                "{} no tiene pizarra para su formato",
                t.id
            );
        }
    }

    #[test]
    fn list_families_devuelve_las_tres_con_identidad() {
        let families = list_families();
        assert_eq!(families.len(), 3);
        assert_eq!(families[0].id, "lyrics");
        assert_eq!(families[0].label, "Gradiente");
        assert_eq!(families[1].id, "editorial");
        assert_eq!(families[1].label, "Editorial");
        assert_eq!(families[2].id, "discografia");
        assert_eq!(families[2].label, "Discografía");
        for family in &families {
            assert!(!family.desc.is_empty());
            assert!(!family.font_note.is_empty());
        }
    }

    #[test]
    fn abrir_video_exportado_rechaza_rutas_inexistentes() {
        let err = open_exported_file("no-existe-exportacion.mp4".into())
            .expect_err("un archivo inexistente no se abre");
        assert!(err.contains("ya no existe"), "mensaje honesto: {err}");
    }

    #[test]
    fn el_catalogo_lleva_la_familia_correcta_por_plantilla() {
        let expected = [
            ("lyrics", vec!["LYRICS_H_DER", "LYRICS_H_IZQ", "LYRICS_V"]),
            ("editorial", vec!["EDITORIAL_H", "EDITORIAL_V"]),
            (
                "discografia",
                vec![
                    "DISCOGRAFIA_H",
                    "DISCOGRAFIA_V",
                    "DISCOGRAFIA_RETRATO",
                    "DISCOGRAFIA_RETRATO_V",
                ],
            ),
        ];
        for (family, ids) in expected {
            for id in ids {
                let item = kumbia_render::template_catalog()
                    .into_iter()
                    .find(|t| t.id == id)
                    .expect("la plantilla debe existir");
                assert_eq!(item.family, family, "{}: familia equivocada", id);
            }
        }
        let catalog = kumbia_render::template_catalog();
        assert_eq!(catalog.len(), 12, "las 9 de canción más las 3 de rockola");
        assert!(catalog.iter().all(|item| item.family != "chicha"));
        for id in [
            kumbia_render::ROCKOLA_TEMPLATE_ID,
            kumbia_render::ROCKOLA_PERFIL_TEMPLATE_ID,
            kumbia_render::ROCKOLA_EDITORIAL_TEMPLATE_ID,
        ] {
            let rockola = catalog
                .iter()
                .find(|item| item.id == id)
                .unwrap_or_else(|| panic!("la plantilla de rockola {id} debe existir"));
            assert!(rockola.hidden, "{id}: no se ofrece en canciones");
            assert_eq!(rockola.family, "lyrics");
        }
        assert!(catalog.iter().all(|item| item.id != "RB"));
    }

    #[test]
    fn el_formato_rockola_lista_sus_plantillas_y_rechaza_las_de_cancion() {
        let opciones = list_rockola_templates();
        let ids: Vec<&str> = opciones.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                kumbia_render::ROCKOLA_TEMPLATE_ID,
                kumbia_render::ROCKOLA_PERFIL_TEMPLATE_ID,
                kumbia_render::ROCKOLA_EDITORIAL_TEMPLATE_ID
            ]
        );

        let mut proyecto = RockolaProject {
            schema: ROCKOLA_SCHEMA,
            kind: PieceKind::Rockola,
            audio: AudioRef {
                path: "audio.mp3".into(),
                duration_ms: 1_000,
            },
            template: TemplateRef {
                id: kumbia_render::ROCKOLA_PERFIL_TEMPLATE_ID.into(),
                params: Default::default(),
            },
            render: RenderSpec {
                width: 1920,
                height: 1080,
                fps: 60,
                crf: 20,
            },
            segments: vec![kumbia_core::RockolaSegment {
                start_ms: 0,
                end_ms: 1_000,
                meta: Meta::default(),
                artwork_path: None,
                artist_photo_path: None,
                lyric_lines: Vec::new(),
            }],
            photo_cues: Vec::new(),
        };
        let template = rockola_template(&proyecto).expect("la plantilla nueva es válida");
        assert_eq!(template.layout, kumbia_core::TemplateLayout::RockolaPerfil);
        proyecto.template.id = "LYRICS_H_DER".into();
        assert!(rockola_template(&proyecto)
            .unwrap_err()
            .contains("no es una plantilla del formato Rockola"));
        proyecto.template.id = kumbia_render::LEGACY_ROCKOLA_TEMPLATE_ID.into();
        assert!(rockola_template(&proyecto).is_ok());
    }

    #[test]
    fn la_vista_previa_de_rockola_acepta_todas_sus_plantillas() {
        let base = std::env::temp_dir();
        for id in [
            kumbia_render::ROCKOLA_TEMPLATE_ID,
            kumbia_render::ROCKOLA_PERFIL_TEMPLATE_ID,
            kumbia_render::ROCKOLA_EDITORIAL_TEMPLATE_ID,
        ] {
            let proyecto = RockolaProject {
                schema: ROCKOLA_SCHEMA,
                kind: PieceKind::Rockola,
                audio: AudioRef {
                    path: "audio.mp3".into(),
                    duration_ms: 2_000,
                },
                template: TemplateRef {
                    id: id.into(),
                    params: Default::default(),
                },
                render: RenderSpec {
                    width: 1920,
                    height: 1080,
                    fps: 60,
                    crf: 20,
                },
                segments: vec![
                    kumbia_core::RockolaSegment {
                        start_ms: 0,
                        end_ms: 1_000,
                        meta: Meta {
                            title: Some("Uno".into()),
                            artist: Some("Artista".into()),
                            album: Some("Álbum".into()),
                            year: Some(2001),
                            ..Meta::default()
                        },
                        artwork_path: None,
                        artist_photo_path: None,
                        lyric_lines: Vec::new(),
                    },
                    kumbia_core::RockolaSegment {
                        start_ms: 1_000,
                        end_ms: 2_000,
                        meta: Meta::default(),
                        artwork_path: None,
                        artist_photo_path: None,
                        lyric_lines: Vec::new(),
                    },
                ],
                photo_cues: Vec::new(),
            };
            let (mut preview, warnings) =
                build_rockola_preview(&proyecto, &base, 640).expect("preview de rockola");
            assert!(warnings.is_empty(), "{id}: {warnings:?}");
            let frame = preview.compose(500);
            assert_eq!((frame.width(), frame.height()), (640, 360), "{id}");
        }
    }

    #[test]
    fn restablecer_usa_los_defaults_de_la_plantilla_y_conserva_el_diseno() {
        let lyrics = kumbia_render::embedded_template("LYRICS_H_DER").unwrap();
        let params = default_params_for(&lyrics, "landscape");
        assert_eq!(params.format, "landscape");
        assert_eq!(params.template.as_deref(), Some("LYRICS_H_DER"));
        assert_eq!(params.font, "sora");
        assert_eq!(params.ficha, "full");
        assert_eq!(params.lyric_size, 1.0);
        assert_eq!(params.lyric_weight, "bold");
        assert_eq!(params.lyric_lines, 3);
        assert_eq!(params.artwork_path, None);
        assert!(params.artwork_h_focus_x.is_none());

        let vertical = kumbia_render::embedded_template("LYRICS_V").unwrap();
        let params = default_params_for(&vertical, "vertical");
        assert_eq!(params.format, "vertical");
        assert_eq!(params.template.as_deref(), Some("LYRICS_V"));
    }

    #[test]
    fn retrato_lee_el_ajuste_de_portada_y_su_degradado() {
        let template = kumbia_render::embedded_template("DISCOGRAFIA_RETRATO").unwrap();
        let params = default_params_for(&template, "landscape");
        assert_eq!(params.artwork_fit, "cover");
        assert_eq!(params.backdrop_palette, "auto");

        let mut target = template.clone();
        let custom = Params {
            artwork_fit: "contain".into(),
            backdrop_palette: "violeta".into(),
            ..Params::default()
        };
        apply_ui_params(&mut target, &custom);
        assert_eq!(
            target
                .param_default("artwork_fit")
                .and_then(serde_json::Value::as_str),
            Some("contain")
        );
        assert_eq!(
            target
                .param_default("backdrop_palette")
                .and_then(serde_json::Value::as_str),
            Some("violeta")
        );
    }

    #[test]
    fn restablecer_toma_los_defaults_del_manifiesto() {
        let template = kumbia_render::embedded_template("LYRICS_H_DER").unwrap();
        let params = default_params_for(&template, "landscape");
        assert_eq!(params.font, "sora");
        assert_eq!(params.highlight, "wipe");
        assert_eq!(params.backdrop_palette, "auto");
        assert_eq!(params.lyric_align, "center");
        assert_eq!(params.lyric_lines, 3);
        assert_eq!(params.artwork_focus_x, 0.5);
        assert_eq!(params.artwork_focus_y, 0.5);
        assert_eq!(params.artwork_zoom, 1.0);
    }

    #[test]
    fn los_perfiles_tipograficos_van_y_vuelven_en_el_sidecar() {
        let mut params = Params::default();
        params.family_profiles.insert(
            "lyrics".into(),
            TypeProfile {
                font: "sora".into(),
                weight: "bold".into(),
                size: 1.2,
                color: "auto".into(),
                next_color: "#22D3EE".into(),
                align: "left".into(),
                lines: 2,
                backdrop_palette: Some("auto".into()),
                backdrop_color: Some("#1b0b33".into()),
                backdrop_glow: Some("#7c3aed".into()),
                backdrop_intensity: Some(0.6),
                backdrop_direction: Some("diagonal".into()),
            },
        );
        params.family_profiles.insert(
            "editorial".into(),
            TypeProfile {
                font: "montserrat".into(),
                weight: "extrabold".into(),
                size: 1.15,
                color: "#FFC61A".into(),
                next_color: "auto".into(),
                align: "left".into(),
                lines: 1,
                backdrop_palette: None,
                backdrop_color: None,
                backdrop_glow: None,
                backdrop_intensity: None,
                backdrop_direction: None,
            },
        );
        params.family_profiles.insert(
            "discografia".into(),
            TypeProfile {
                font: "inter".into(),
                weight: "normal".into(),
                size: 1.0,
                color: "auto".into(),
                next_color: "auto".into(),
                align: "center".into(),
                lines: 3,
                backdrop_palette: None,
                backdrop_color: None,
                backdrop_glow: None,
                backdrop_intensity: None,
                backdrop_direction: None,
            },
        );

        let raw = serde_json::to_string(&params).expect("debe serializar");
        let back: Params = serde_json::from_str(&raw).expect("debe deserializar");
        assert_eq!(back.family_profiles, params.family_profiles);
        assert_eq!(back.family_profiles.len(), 3);
        let lyrics = back
            .family_profiles
            .get("lyrics")
            .expect("la clave lyrics sobrevive");
        assert_eq!(lyrics.font, "sora");
        assert_eq!(lyrics.next_color, "#22D3EE");
        assert_eq!(lyrics.backdrop_direction.as_deref(), Some("diagonal"));
    }

    #[test]
    fn un_perfil_viejo_sin_campos_de_aspecto_abre_con_nulos() {
        // Un sidecar escrito antes del contrato: el perfil solo traía tipografía.
        let raw = r#"{
            "font": "sora",
            "weight": "bold",
            "size": 1.2,
            "color": "auto",
            "align": "left",
            "lines": 2
        }"#;
        let profile: TypeProfile = serde_json::from_str(raw).expect("debe deserializar");
        assert_eq!(profile.font, "sora");
        assert_eq!(profile.next_color, "auto");
        assert!(profile.backdrop_palette.is_none());
        assert!(profile.backdrop_color.is_none());
        assert!(profile.backdrop_glow.is_none());
        assert!(profile.backdrop_intensity.is_none());
        assert!(profile.backdrop_direction.is_none());
    }

    #[test]
    fn una_cuarta_familia_persiste_y_se_relee() {
        let mut params = Params::default();
        params.family_profiles.insert(
            "rockola".into(),
            TypeProfile {
                font: "bangers".into(),
                weight: "normal".into(),
                size: 1.0,
                color: "auto".into(),
                next_color: "auto".into(),
                align: "center".into(),
                lines: 3,
                backdrop_palette: None,
                backdrop_color: None,
                backdrop_glow: None,
                backdrop_intensity: None,
                backdrop_direction: None,
            },
        );

        let raw = serde_json::to_string(&params).expect("debe serializar");
        let back: Params = serde_json::from_str(&raw).expect("debe deserializar");
        let rockola = back
            .family_profiles
            .get("rockola")
            .expect("la cuarta familia sobrevive");
        assert_eq!(rockola.font, "bangers");
        assert_eq!(rockola.lines, 3);
    }

    #[test]
    fn el_logo_editorial_lee_su_posicion_del_manifiesto() {
        let template = kumbia_render::embedded_template("EDITORIAL_V").expect("debe existir");
        let params = default_params_for(&template, "vertical");
        assert_eq!(params.editorial_logo_x, 0.11);
        assert_eq!(params.editorial_logo_y, 0.08);
    }

    #[test]
    fn un_sidecar_viejo_sin_logo_customized_abre_en_falso() {
        let mut value = serde_json::to_value(Params::default()).expect("Params es un objeto");
        value
            .as_object_mut()
            .expect("Params es un objeto")
            .remove("logo_customized");
        let back: Params = serde_json::from_value(value).expect("debe abrir");
        assert!(!back.logo_customized);
    }

    #[test]
    fn apply_ui_params_no_pisa_el_logo_de_fabrica_sin_logo_customized() {
        let template = kumbia_render::embedded_template("LYRICS_H_DER").expect("debe existir");
        let manifest_x = template
            .param_default("editorial_logo_x")
            .and_then(serde_json::Value::as_f64)
            .expect("Gradiente declara la posición del logo");

        let mut target = template.clone();
        let params = Params {
            editorial_logo_x: 0.2,
            editorial_logo_y: 0.2,
            editorial_logo_scale: 1.3,
            logo_customized: false,
            ..Params::default()
        };
        apply_ui_params(&mut target, &params);

        assert_eq!(
            target
                .param_default("editorial_logo_x")
                .and_then(serde_json::Value::as_f64),
            Some(manifest_x)
        );
    }

    #[test]
    fn apply_ui_params_no_pisa_el_logo_de_fabrica_en_plantillas_con_region_logo() {
        let params = Params {
            editorial_logo_x: 0.2,
            editorial_logo_y: 0.2,
            editorial_logo_scale: 1.3,
            logo_customized: false,
            ..Params::default()
        };
        for id in [
            "DISCOGRAFIA_H",
            "DISCOGRAFIA_V",
            "DISCOGRAFIA_RETRATO",
            "DISCOGRAFIA_RETRATO_V",
            "EDITORIAL_V",
        ] {
            let template = kumbia_render::embedded_template(id).expect("debe existir");
            assert!(template.region("logo").is_some(), "{id} usa la región logo");
            let expected = |key: &str| {
                template
                    .param_default(key)
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or_else(|| panic!("{id} declara {key}"))
            };
            let (x, y, scale) = (
                expected("editorial_logo_x"),
                expected("editorial_logo_y"),
                expected("editorial_logo_scale"),
            );
            let mut target = template.clone();
            apply_ui_params(&mut target, &params);
            let got = |key: &str| {
                target
                    .param_default(key)
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or_default()
            };
            assert!((got("editorial_logo_x") - x).abs() < 1e-6, "{id} x");
            assert!((got("editorial_logo_y") - y).abs() < 1e-6, "{id} y");
            assert!(
                (got("editorial_logo_scale") - scale).abs() < 1e-6,
                "{id} escala"
            );
        }
    }

    #[test]
    fn apply_ui_params_aplica_el_logo_cuando_logo_customized_es_verdadero() {
        let mut target = kumbia_render::embedded_template("LYRICS_H_DER").expect("debe existir");
        let params = Params {
            editorial_logo_x: 0.2,
            editorial_logo_y: 0.3,
            editorial_logo_scale: 1.25,
            logo_customized: true,
            ..Params::default()
        };
        apply_ui_params(&mut target, &params);

        let number = |key: &str| {
            target
                .param_default(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_default()
        };
        assert!((number("editorial_logo_x") - 0.2).abs() < 1e-6);
        assert!((number("editorial_logo_y") - 0.3).abs() < 1e-6);
        assert!((number("editorial_logo_scale") - 1.25).abs() < 1e-6);
    }

    #[test]
    fn la_imagen_editorial_lee_su_posicion_del_manifiesto() {
        let template = kumbia_render::embedded_template("EDITORIAL_H").expect("debe existir");
        let params = default_params_for(&template, "landscape");
        assert_eq!(params.editorial_cover_x, 0.4375);
        assert_eq!(params.editorial_cover_y, 0.2475);
    }

    #[test]
    fn la_composicion_se_guarda_por_formato_y_comparte_la_imagen() {
        let params = Params {
            format: "landscape".into(),
            template: Some("EDITORIAL_H".into()),
            editorial_lyric_offset: 0.12,
            artwork_path: Some("portada.png".into()),
            lyric_tracking: 3.0,
            ..Params::default()
        };

        let profiles = ensure_format_profiles(&params, 60, FormatProfiles::new());
        let horizontal = profiles.get("landscape").expect("falta horizontal");
        let vertical = profiles.get("vertical").expect("falta vertical");

        assert_eq!(horizontal.params.template.as_deref(), Some("EDITORIAL_H"));
        assert_eq!(vertical.params.template.as_deref(), Some("EDITORIAL_V"));
        assert_eq!(horizontal.params.editorial_lyric_offset, 0.12);
        assert_eq!(vertical.params.editorial_lyric_offset, -0.06);
        assert_eq!(vertical.params.artwork_path.as_deref(), Some("portada.png"));
        assert_eq!(horizontal.params.lyric_tracking, -2.0);
        assert_eq!(vertical.params.lyric_tracking, -2.0);
        assert_eq!(horizontal.fps, 60);
        assert_eq!(vertical.fps, 60);
    }

    #[test]
    fn cambiar_de_formato_conserva_la_composicion_de_cada_uno() {
        let horizontal = Params {
            format: "landscape".into(),
            template: Some("EDITORIAL_H".into()),
            editorial_lyric_offset: 0.12,
            artwork_path: Some("portada.png".into()),
            ..Params::default()
        };

        let mut profiles = ensure_format_profiles(&horizontal, 60, FormatProfiles::new());

        // El usuario ajusta la vertical y vuelve a guardar.
        let mut vertical = profiles
            .get("vertical")
            .expect("falta vertical")
            .params
            .clone();
        vertical.editorial_lyric_offset = 0.04;
        profiles = ensure_format_profiles(&vertical, 30, profiles);

        let horizontal_back = profiles.get("landscape").expect("falta horizontal");
        let vertical_back = profiles.get("vertical").expect("falta vertical");
        assert_eq!(horizontal_back.params.editorial_lyric_offset, 0.12);
        assert_eq!(vertical_back.params.editorial_lyric_offset, 0.04);
        assert_eq!(
            vertical_back.params.artwork_path.as_deref(),
            Some("portada.png")
        );
        assert_eq!(
            horizontal_back.params.template.as_deref(),
            Some("EDITORIAL_H")
        );
        assert_eq!(
            vertical_back.params.template.as_deref(),
            Some("EDITORIAL_V")
        );
    }

    #[test]
    fn los_perfiles_por_formato_van_y_vuelven_en_el_sidecar() {
        let params = Params {
            format: "landscape".into(),
            template: Some("EDITORIAL_H".into()),
            editorial_lyric_offset: 0.12,
            ..Params::default()
        };
        let profiles = ensure_format_profiles(&params, 60, FormatProfiles::new());
        let file = ProjectFile {
            schema: PROJECT_FILE_SCHEMA,
            meta: Meta::default(),
            params,
            fps: 60,
            format_profiles: profiles,
            manual_lyrics: None,
            manual_lines: None,
            lyrics_source: LyricsSource::Manual,
        };

        let raw = serde_json::to_string(&file).expect("debe serializar");
        let back: ProjectFile = serde_json::from_str(&raw).expect("debe deserializar");
        assert_eq!(
            back.format_profiles["landscape"]
                .params
                .editorial_lyric_offset,
            0.12
        );
        assert_eq!(
            back.format_profiles["vertical"]
                .params
                .editorial_lyric_offset,
            -0.06
        );
        assert_eq!(back.format_profiles["landscape"].fps, 60);
        assert_eq!(back.format_profiles["vertical"].fps, 60);
    }

    #[test]
    fn un_sidecar_viejo_sin_perfiles_sigue_abriendo() {
        let mut value = serde_json::to_value(Params::default()).expect("debe serializar");
        value
            .as_object_mut()
            .expect("Params es un objeto")
            .remove("family_profiles");
        let back: Params = serde_json::from_value(value).expect("debe abrir");
        assert!(!back.family_profiles.contains_key("lyrics"));
        assert!(!back.family_profiles.contains_key("editorial"));
        assert!(!back.family_profiles.contains_key("chicha"));
    }

    #[test]
    fn el_lrc_del_editor_va_y_vuelve() {
        assert_eq!(lyrics_editor::timestamp(65_230), "01:05.23");
        let lines = vec![
            EditorLine {
                text: "Uno".into(),
                start_ms: Some(1_000),
                end_ms: None,
                effective_end_ms: None,
                blank: false,
            },
            EditorLine {
                text: "Dos".into(),
                start_ms: Some(4_500),
                end_ms: None,
                effective_end_ms: None,
                blank: false,
            },
            EditorLine {
                text: String::new(),
                start_ms: None,
                end_ms: None,
                effective_end_ms: None,
                blank: true,
            },
            EditorLine {
                text: "Tres".into(),
                start_ms: None,
                end_ms: None,
                effective_end_ms: None,
                blank: false,
            },
        ];
        let lrc = lrc_from_lines(&lines);
        assert_eq!(lrc, "[00:01.00] Uno\n[00:04.50] Dos\n\nTres\n");

        let back = lines_from_lrc(&lrc);
        assert_eq!(back.len(), 4);
        assert_eq!(back[0].text, "Uno");
        assert_eq!(back[0].start_ms, Some(1_000));
        assert_eq!(back[1].start_ms, Some(4_500));
        assert!(back[2].blank);
        assert_eq!(back[3].text, "Tres");
        assert_eq!(back[3].start_ms, None);
    }

    #[test]
    fn un_salto_inicial_se_convierte_en_separador() {
        let lines = lines_from_lrc("\nUno\nDos\n");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].blank);
        assert_eq!(lines[0].text, "");
        assert_eq!(lines[1].text, "Uno");
        assert_eq!(lines[2].text, "Dos");
    }

    #[test]
    fn el_bom_no_tapa_el_salto_inicial() {
        let lines = lines_from_lrc("\u{FEFF}\nUno\n");
        assert_eq!(lines.len(), 2);
        assert!(lines[0].blank);
        assert_eq!(lines[1].text, "Uno");
    }

    #[test]
    fn un_texto_sin_salto_inicial_no_gana_separador() {
        let lines = lines_from_lrc("Uno\nDos\n");
        assert_eq!(lines.len(), 2);
        assert!(!lines[0].blank);
        assert_eq!(lines[0].text, "Uno");
    }

    #[test]
    fn el_separador_inicial_sobrevive_la_ida_y_vuelta() {
        let lines = vec![
            separator(),
            note_separator(Some(1_000), None),
            text_line("Uno", Some(3_000), None),
        ];
        let lrc = lrc_from_lines(&lines);
        assert!(
            lrc.starts_with('\n'),
            "el separador inicial debe quedar: {lrc:?}"
        );
        let back = lines_from_lrc(&lrc);
        assert_eq!(back.len(), 3);
        assert!(back[0].blank);
        assert_eq!(back[0].text, "");
        assert!(back[1].blank);
        assert_eq!(back[1].text, "♪");
        assert_eq!(back[1].start_ms, Some(1_000));
        assert_eq!(back[2].text, "Uno");
        assert_eq!(back[2].start_ms, Some(3_000));
    }

    #[test]
    fn el_separador_inicial_ante_letra_sobrevive_la_ida_y_vuelta() {
        let lines = vec![separator(), text_line("Uno", Some(1_000), None)];
        let lrc = lrc_from_lines(&lines);
        let back = lines_from_lrc(&lrc);
        assert_eq!(back.len(), 2);
        assert!(back[0].blank);
        assert_eq!(back[0].text, "");
        assert_eq!(back[1].text, "Uno");
        assert_eq!(back[1].start_ms, Some(1_000));
    }

    #[test]
    fn las_lineas_del_editor_llegan_por_ipc_con_sus_campos() {
        let raw = r#"[
            {"text":"Uno","start_ms":1000,"end_ms":2500,"blank":false},
            {"text":"","start_ms":null,"end_ms":null,"blank":true},
            {"text":"Dos","start_ms":null,"end_ms":null,"blank":false}
        ]"#;
        let lines: Vec<EditorLine> = serde_json::from_str(raw).expect("el IPC debe parsear");
        assert_eq!(lines[0].end_ms, Some(2_500));
        assert_eq!(lrc_from_lines(&lines), "[00:01.00] Uno\n\nDos\n");
    }

    #[test]
    fn el_doc_del_editor_calcula_fin_automatico_y_respeta_el_manual() {
        let lines = vec![
            EditorLine {
                text: "Uno".into(),
                start_ms: Some(1_000),
                end_ms: None,
                effective_end_ms: None,
                blank: false,
            },
            EditorLine {
                text: "Dos".into(),
                start_ms: Some(5_000),
                end_ms: Some(6_000),
                effective_end_ms: None,
                blank: false,
            },
            EditorLine {
                text: "Tres".into(),
                start_ms: Some(8_000),
                end_ms: None,
                effective_end_ms: None,
                blank: false,
            },
        ];
        let doc = doc_from_lines(&lines);
        let cues: Vec<&kumbia_core::Cue> = doc.stanzas.iter().flatten().collect();
        assert_eq!(cues[0].end_ms, Some(4_960));
        assert_eq!(cues[1].end_ms, Some(6_000));
        assert!(cues[2].end_ms.is_none(), "la última usa la estimación");

        let view = with_effective_ends(lines, &doc);
        assert_eq!(view[0].effective_end_ms, Some(4_960));
        assert_eq!(view[1].effective_end_ms, Some(6_000));
        assert!(view[2].effective_end_ms.is_some_and(|end| end > 8_000));
    }

    #[test]
    fn la_fuente_de_letra_cae_a_la_que_existe() {
        let tag_lines = vec![text_line("Del tag", Some(1_000), Some(2_000))];
        let manual_lines = vec![text_line("Manual", Some(2_000), Some(3_000))];
        let tag = Some(tag_lines.clone());
        let manual = Some(manual_lines.clone());
        assert_eq!(
            select_lines(&tag, &manual, LyricsSource::Manual),
            (LyricsSource::Manual, manual_lines.clone())
        );
        assert_eq!(
            select_lines(&tag, &manual, LyricsSource::Tag),
            (LyricsSource::Tag, tag_lines.clone())
        );
        assert_eq!(
            select_lines(&None, &manual, LyricsSource::Tag),
            (LyricsSource::Manual, manual_lines.clone())
        );
        assert_eq!(
            select_lines(&tag, &None, LyricsSource::Manual),
            (LyricsSource::Tag, tag_lines)
        );
        assert_eq!(
            select_lines(&None, &None, LyricsSource::Manual),
            (LyricsSource::Manual, Vec::new())
        );
    }

    #[test]
    fn un_sidecar_viejo_sin_letra_manual_migra() {
        let audio = std::env::temp_dir().join(format!("kumbia-migra-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let raw = serde_json::json!({
            "schema": 1,
            "meta": Meta::default(),
            "params": Params::default(),
            "fps": 30,
        })
        .to_string();
        let sidecar = write_sidecar_raw(audio_str, &raw);

        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: Some("Vieja".into()),
            artist: None,
        };
        let (file, warning) = load_project(audio_str, &info).expect("el sidecar debe abrir");
        assert!(warning.is_none());
        assert_eq!(file.schema, 1);
        assert_eq!(file.fps, 60);
        assert!(file.manual_lyrics.is_none());
        assert_eq!(file.lyrics_source, LyricsSource::Tag);

        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn guardar_proyecto_no_crea_archivos_junto_al_audio() {
        let dir = std::env::temp_dir().join(format!("kumbia-sin-residuos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("tema.mp3");
        std::fs::write(&audio, b"audio falso").unwrap();
        let audio_str = audio.to_str().unwrap();

        write_project(
            audio_str,
            &Meta::default(),
            &Params::default(),
            60,
            &FormatProfiles::new(),
            None,
            None,
            LyricsSource::Tag,
        )
        .unwrap();

        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["tema.mp3".to_string()],
            "la carpeta del audio no debe recibir ningún archivo extra"
        );
        assert!(
            project_path(audio_str).exists(),
            "el proyecto se guarda en los datos de la app"
        );

        let _ = std::fs::remove_file(project_path(audio_str));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrar_sidecar_y_respaldo_legados_limpia_la_carpeta_del_audio() {
        let dir = std::env::temp_dir().join(format!("kumbia-legado-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("tema.mp3");
        std::fs::write(&audio, b"audio falso").unwrap();
        let audio_str = audio.to_str().unwrap();
        let raw = serde_json::json!({
            "schema": PROJECT_FILE_SCHEMA,
            "meta": Meta {
                title: Some("Desde el sidecar viejo".into()),
                ..Meta::default()
            },
            "params": Params::default(),
            "fps": 60,
        })
        .to_string();
        let legacy_sidecar = std::path::PathBuf::from(format!("{audio_str}.kumbia.json"));
        let legacy_backup = std::path::PathBuf::from(format!("{audio_str}.kumbia-bak"));
        std::fs::write(&legacy_sidecar, raw).unwrap();
        std::fs::write(&legacy_backup, b"respaldo viejo").unwrap();

        let (loaded, warning) = load_project(audio_str, &audio_info(None)).expect("abre");
        assert!(warning.is_none());
        assert_eq!(loaded.meta.title.as_deref(), Some("Desde el sidecar viejo"));

        assert!(
            !legacy_sidecar.exists(),
            "el sidecar viejo sale de la carpeta"
        );
        assert!(
            !legacy_backup.exists(),
            "el respaldo viejo sale de la carpeta"
        );
        assert!(project_path(audio_str).exists());
        assert!(audio_backup_path(audio_str).exists());
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["tema.mp3".to_string()],
            "solo queda el audio en su carpeta"
        );

        let _ = std::fs::remove_file(project_path(audio_str));
        let _ = std::fs::remove_file(audio_backup_path(audio_str));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_proyecto_con_30_fps_migra_a_60() {
        let audio = std::env::temp_dir().join(format!("kumbia-fps30-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let raw = serde_json::json!({
            "schema": PROJECT_FILE_SCHEMA,
            "meta": Meta::default(),
            "params": Params::default(),
            "fps": 30,
        })
        .to_string();
        let sidecar = write_sidecar_raw(audio_str, &raw);

        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: Some("A 30".into()),
            artist: None,
        };
        let (file, warning) = load_project(audio_str, &info).expect("el sidecar debe abrir");
        assert!(warning.is_none());
        assert_eq!(file.fps, 60);

        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn reset_project_deja_la_sesion_y_el_sidecar_en_sesenta_fps() {
        let audio =
            std::env::temp_dir().join(format!("kumbia-reset-fps-{}.mp3", std::process::id()));
        let audio_str = audio.to_string_lossy().to_string();
        let params = Params {
            template: Some("LYRICS_H_DER".into()),
            format: "landscape".into(),
            lyric_size: 1.4,
            ..Params::default()
        };
        let template = parse_template(&params).expect("plantilla");
        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 60_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: Some("Reset".into()),
            artist: None,
        };
        let lines = vec![text_line("Hola", Some(1_000), Some(2_000))];
        let doc = doc_from_lines(&lines);
        let meta = info.meta();
        let preview = build_preview(
            &doc,
            &template,
            &info,
            None,
            None,
            None,
            &[],
            &params,
            &meta,
            480,
        )
        .expect("vista previa");
        let mut session = Session {
            audio: audio_str.clone(),
            info,
            doc,
            template,
            preview,
            preview_width: 480,
            preview_alt: None,
            peaks: Vec::new(),
            params,
            meta,
            fps: 60,
            artwork: None,
            badge: None,
            logo: None,
            format_profiles: FormatProfiles::new(),
            tag_lrc: None,
            tag_lines: None,
            manual_lrc: None,
            manual_lines: None,
            lyrics_source: LyricsSource::Tag,
            lyrics_lines: lines.clone(),
            lyrics_text: lrc_from_lines(&lines),
        };

        let result = reset_session_project(&mut session).expect("reinicio");
        assert_eq!(result.fps, 60);
        assert_eq!(session.fps, 60);
        assert_eq!(
            result
                .format_profiles
                .get("landscape")
                .expect("perfil activo")
                .fps,
            60
        );
        assert_eq!(
            result
                .format_profiles
                .get("vertical")
                .expect("perfil contrario")
                .fps,
            60
        );
        let raw = std::fs::read_to_string(project_path(&audio_str)).expect("sidecar");
        let saved: ProjectFile = serde_json::from_str(&raw).expect("json");
        assert_eq!(saved.fps, 60);
        assert_eq!(
            saved
                .format_profiles
                .get("landscape")
                .expect("perfil activo")
                .fps,
            60
        );

        let _ = std::fs::remove_file(project_path(&audio_str));
    }

    #[test]
    fn guardar_letra_manual_escribe_el_esquema_actual() {
        let audio = std::env::temp_dir().join(format!("kumbia-manual-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let sidecar = project_path(audio_str);
        let lines = vec![EditorLine {
            text: "Hola".into(),
            start_ms: Some(1_000),
            end_ms: Some(2_500),
            effective_end_ms: None,
            blank: false,
        }];
        write_project(
            audio_str,
            &Meta::default(),
            &Params::default(),
            30,
            &FormatProfiles::new(),
            Some("[00:01.00] Hola\n"),
            Some(&lines),
            LyricsSource::Manual,
        )
        .unwrap();

        let raw = std::fs::read_to_string(&sidecar).unwrap();
        let file: ProjectFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(file.schema, PROJECT_FILE_SCHEMA);
        assert_eq!(file.manual_lyrics.as_deref(), Some("[00:01.00] Hola\n"));
        assert_eq!(file.manual_lines.unwrap()[0].end_ms, Some(2_500));
        assert_eq!(file.lyrics_source, LyricsSource::Manual);

        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn resoluciones_de_preview_y_exportacion() {
        let p_land = preview_spec("landscape", 800);
        assert_eq!((p_land.width, p_land.height), (800, 450));
        let p_vert = preview_spec("vertical", 450);
        assert_eq!((p_vert.width, p_vert.height), (450, 800));

        let e_land = export_spec("landscape", 30);
        assert_eq!((e_land.width, e_land.height, e_land.fps), (1920, 1080, 60));
        let e_vert = export_spec("vertical", 60);
        assert_eq!((e_vert.width, e_vert.height, e_vert.fps), (1080, 1920, 60));
    }

    #[test]
    fn proyecto_inexistente_o_corrupto_cae_a_metadatos_del_audio() {
        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: Some(104),
            album: Some("Sentimientos".into()),
            year: Some(1982),
            label: Some("Infopesa".into()),
            catalog: Some("INF-1".into()),
            artwork: None,
            title: Some("Los obreros".into()),
            artist: Some("Grupo Celeste".into()),
        };
        let (loaded, warning) =
            load_project("no-existe-este-archivo.mp3", &info).expect("sin sidecar abre desde tags");
        assert_eq!(loaded.meta.title.as_deref(), Some("Los obreros"));
        assert_eq!(loaded.fps, 60);
        assert!(warning.is_none());
    }

    fn write_sidecar_raw(audio: &str, raw: &str) -> std::path::PathBuf {
        let path = project_path(audio);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, raw).unwrap();
        path
    }

    #[test]
    fn sidecar_corrupto_avisa_y_se_respalda_antes_de_pisarlo() {
        let dir = std::env::temp_dir();
        let audio = dir.join(format!("kumbia-test-{}.mp3", std::process::id()));
        let audio = audio.to_str().unwrap();
        let sidecar = write_sidecar_raw(audio, "{ esto no es json");

        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: Some("Título del tag".into()),
            artist: None,
        };

        let (loaded, warning) =
            load_project(audio, &info).expect("un sidecar corrupto degrada con aviso, no error");
        // Se avisó y se usaron los tags…
        assert!(warning.is_some());
        assert_eq!(loaded.meta.title.as_deref(), Some("Título del tag"));
        // …pero el original dañado sobrevive en el respaldo.
        assert!(sidecar.with_extension("bak").exists());

        // Una segunda apertura corrupta no pisa el primer respaldo.
        std::fs::write(&sidecar, "{ esto tampoco es json").unwrap();
        let (loaded2, warning2) = load_project(audio, &info).expect("sigue degradando con aviso");
        assert!(warning2.is_some());
        assert_eq!(loaded2.meta.title.as_deref(), Some("Título del tag"));
        let projects = sidecar.parent().unwrap();
        let baks: Vec<_> = std::fs::read_dir(projects)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                name.starts_with(
                    &sidecar
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .replace(".json", ""),
                ) && name.contains(".bak")
            })
            .collect();
        assert!(
            baks.len() >= 2,
            "cada corrupción preserva su copia junto al proyecto, no al audio: {baks:?}"
        );
        for bak in &baks {
            let _ = std::fs::remove_file(bak);
        }

        std::fs::remove_file(&sidecar).ok();
        std::fs::remove_file(sidecar.with_extension("bak")).ok();
    }

    #[test]
    fn un_sidecar_de_una_version_futura_se_rechaza_intacto() {
        let audio = std::env::temp_dir().join(format!("kumbia-future-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let raw = serde_json::json!({
            "schema": PROJECT_FILE_SCHEMA + 1,
            "meta": Meta::default(),
            "params": Params::default(),
            "fps": 60,
        })
        .to_string();
        let sidecar = write_sidecar_raw(audio_str, &raw);

        let info = AudioInfo {
            lrc: None,
            sync_json: None,
            container: kumbia_tags::Container::Mp3,
            duration_ms: 120_000,
            bpm: None,
            album: None,
            year: None,
            label: None,
            catalog: None,
            artwork: None,
            title: None,
            artist: None,
        };

        let result = load_project(audio_str, &info);
        let err = result.expect_err("una versión futura no se abre degradada");
        assert!(err.contains("más nueva"), "el error debe explicarlo: {err}");
        assert_eq!(
            std::fs::read_to_string(&sidecar).unwrap(),
            raw,
            "el archivo futuro queda intacto en su sitio"
        );

        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn un_sidecar_futuro_con_forma_distinta_se_rechaza_intacto() {
        let audio =
            std::env::temp_dir().join(format!("kumbia-future-shape-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let raw = r#"{"schema": 99, "params": {"forma_nueva": true}}"#;
        let sidecar = write_sidecar_raw(audio_str, raw);

        let err = load_project(audio_str, &audio_info(None))
            .expect_err("una versión futura no se abre degradada");
        assert!(err.contains("más nueva"), "el error debe explicarlo: {err}");
        assert_eq!(
            std::fs::read_to_string(&sidecar).unwrap(),
            raw,
            "el archivo futuro queda intacto"
        );
        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn un_error_al_consultar_el_sidecar_no_se_confunde_con_ausencia() {
        let audio =
            std::env::temp_dir().join(format!("kumbia-io-error-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let sidecar = project_path(audio_str);
        if let Some(parent) = sidecar.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        // Un directorio donde debería estar el archivo hace fallar la lectura.
        std::fs::create_dir_all(&sidecar).unwrap();
        let err = load_project(audio_str, &audio_info(None))
            .expect_err("un error de E/S no es «no hay sidecar»");
        assert!(
            err.contains("No se pudo leer el proyecto guardado"),
            "mensaje legible: {err}"
        );
        let _ = std::fs::remove_dir_all(&sidecar);
    }

    #[test]
    fn un_fps_fuera_de_catalogo_vuelve_al_de_fabrica() {
        let audio =
            std::env::temp_dir().join(format!("kumbia-fps-raro-{}.mp3", std::process::id()));
        let audio_str = audio.to_str().unwrap();
        let raw = serde_json::json!({
            "schema": PROJECT_FILE_SCHEMA,
            "meta": Meta::default(),
            "params": Params::default(),
            "fps": 4_000_000_000u32,
            "format_profiles": {
                "landscape": { "fps": 30 },
                "vertical": { "fps": 17 }
            },
        })
        .to_string();
        let sidecar = write_sidecar_raw(audio_str, &raw);

        let (file, warning) =
            load_project(audio_str, &audio_info(None)).expect("el sidecar debe abrir");
        assert!(warning.is_none());
        assert_eq!(file.fps, 60);
        assert_eq!(file.format_profiles["landscape"].fps, 60);
        assert_eq!(file.format_profiles["vertical"].fps, 60);
        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn el_encuadre_fuera_de_rango_no_invalida_la_plantilla() {
        let params = Params {
            format: "landscape".into(),
            artwork_focus_x: 2.0,
            artwork_focus_y: -1.0,
            artwork_zoom: 9.0,
            artwork_h_focus_x: Some(2.0),
            artwork_h_focus_y: Some(-1.0),
            artwork_h_zoom: Some(9.0),
            ..Params::default()
        };
        assert_eq!(params_apply::effective_framing(&params), (1.0, 0.0, 3.0));
        let mut normalized = params.clone();
        normalize_params(&mut normalized);
        assert_eq!(
            (
                normalized.artwork_focus_x,
                normalized.artwork_focus_y,
                normalized.artwork_zoom,
                normalized.artwork_h_focus_x,
                normalized.artwork_h_focus_y,
                normalized.artwork_h_zoom,
            ),
            (1.0, 0.0, 3.0, Some(1.0), Some(0.0), Some(3.0))
        );

        let mut template = kumbia_render::embedded_template("EDITORIAL_H").expect("plantilla");
        apply_ui_params(&mut template, &params);
        assert!(template.validate().is_ok());
        let look = kumbia_render::manifest_look(&template);
        assert_eq!(look.artwork_focus_x, 1.0);
        assert_eq!(look.artwork_focus_y, 0.0);
        assert_eq!(look.artwork_zoom, 3.0);
    }

    #[test]
    fn los_perfiles_comparten_portada_y_colores_pero_no_el_espaciado() {
        let mut overrides = kumbia_render::MetaOverrides::new();
        overrides.insert(
            kumbia_render::MetaField::Title,
            kumbia_render::MetaOverride {
                color: Some("#FF0000".into()),
            },
        );
        let horizontal = Params {
            format: "landscape".into(),
            template: Some("EDITORIAL_H".into()),
            artwork_fit: "contain".into(),
            meta_overrides: overrides,
            lyric_tracking: 5.0,
            ..Params::default()
        };
        let mut profiles = FormatProfiles::new();
        let lyrics_v = kumbia_render::embedded_template("LYRICS_V").expect("plantilla");
        profiles.insert(
            "vertical".into(),
            FormatSnapshot {
                params: default_params_for(&lyrics_v, "vertical"),
                fps: 60,
            },
        );
        let out = ensure_format_profiles(&horizontal, 60, profiles);
        let vertical = &out["vertical"].params;
        assert_eq!(vertical.artwork_fit, "contain");
        assert_eq!(
            vertical
                .meta_overrides
                .get(&kumbia_render::MetaField::Title)
                .and_then(|value| value.color.as_deref()),
            Some("#FF0000")
        );
        // Cada formato conserva el espaciado de su propio manifiesto.
        assert_eq!(out["landscape"].params.lyric_tracking, -2.0);
        assert_eq!(vertical.lyric_tracking, -1.0);
    }

    #[test]
    fn guardar_rockola_en_otra_carpeta_absolutiza_las_rutas_relativas() {
        let old_base = std::env::temp_dir().join("kumbia-rockola-old");
        let mut project = RockolaProject {
            schema: ROCKOLA_SCHEMA,
            kind: PieceKind::Rockola,
            audio: AudioRef {
                path: "audio.mp3".into(),
                duration_ms: 1_000,
            },
            template: TemplateRef {
                id: kumbia_render::ROCKOLA_TEMPLATE_ID.into(),
                params: Default::default(),
            },
            render: RenderSpec {
                width: 1920,
                height: 1080,
                fps: 60,
                crf: 20,
            },
            segments: vec![kumbia_core::RockolaSegment {
                start_ms: 0,
                end_ms: 1_000,
                meta: Meta::default(),
                artwork_path: Some("covers/a.png".into()),
                artist_photo_path: Some("fotos/b.png".into()),
                lyric_lines: Vec::new(),
            }],
            photo_cues: vec![kumbia_core::PhotoCue {
                start_ms: 0,
                end_ms: 1_000,
                image_path: "cues/c.png".into(),
                caption: None,
            }],
        };
        rockola_rebase_paths(&mut project, &old_base);
        assert_eq!(
            project.audio.path,
            old_base.join("audio.mp3").display().to_string()
        );
        assert_eq!(
            project.segments[0].artwork_path.as_deref(),
            Some(old_base.join("covers/a.png").display().to_string().as_str())
        );
        assert_eq!(
            project.segments[0].artist_photo_path.as_deref(),
            Some(old_base.join("fotos/b.png").display().to_string().as_str())
        );
        assert_eq!(
            project.photo_cues[0].image_path,
            old_base.join("cues/c.png").display().to_string()
        );
    }

    #[test]
    fn la_rockola_acota_el_json_y_avisa_de_imagenes_ilegibles() {
        let dir = std::env::temp_dir().join(format!("kumbia-rockola-bound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let json = dir.join("enorme.kumbia-rockola.json");
        let file = std::fs::File::create(&json).unwrap();
        file.set_len(MAX_ROCKOLA_BYTES + 1).unwrap();
        drop(file);
        let err = read_text_bounded(&json, MAX_ROCKOLA_BYTES, "el proyecto rockola")
            .expect_err("un JSON enorme no se lee entero");
        assert!(err.contains("demasiado grande"), "aviso claro: {err}");

        let image = dir.join("grande.png");
        let file = std::fs::File::create(&image).unwrap();
        file.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        drop(file);
        let project = RockolaProject {
            schema: ROCKOLA_SCHEMA,
            kind: PieceKind::Rockola,
            audio: AudioRef {
                path: "audio.mp3".into(),
                duration_ms: 1_000,
            },
            template: TemplateRef {
                id: kumbia_render::ROCKOLA_TEMPLATE_ID.into(),
                params: Default::default(),
            },
            render: RenderSpec {
                width: 1920,
                height: 1080,
                fps: 60,
                crf: 20,
            },
            segments: vec![kumbia_core::RockolaSegment {
                start_ms: 0,
                end_ms: 1_000,
                meta: Meta::default(),
                artwork_path: Some("grande.png".into()),
                artist_photo_path: None,
                lyric_lines: Vec::new(),
            }],
            photo_cues: vec![kumbia_core::PhotoCue {
                start_ms: 0,
                end_ms: 1_000,
                image_path: "grande.png".into(),
                caption: None,
            }],
        };
        let images = rockola_read_images(&project, &dir);
        assert!(images.artworks[0].is_none());
        assert!(images.cues[0].is_empty());
        assert_eq!(images.warnings.len(), 2, "{:?}", images.warnings);
        assert!(images.warnings.iter().all(|w| w.contains("supera")));

        let _ = std::fs::remove_file(&json);
        let _ = std::fs::remove_file(&image);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn el_export_usa_el_look_fijo_del_manifiesto_y_el_fondo_elegido() {
        let mut template = kumbia_render::embedded_template("LYRICS_H_DER").unwrap();
        let params = Params {
            highlight: "full".into(),
            artwork_focus_x: 0.25,
            artwork_focus_y: 0.75,
            artwork_zoom: 1.5,
            backdrop_palette: "violeta".into(),
            ..Params::default()
        };
        apply_ui_params(&mut template, &params);

        let look = kumbia_render::manifest_look(&template);
        assert_eq!(look.look.style, kumbia_render::LyricStyle::Solid);
        assert_eq!(look.look.palette.id, "cine");
        assert_eq!(look.look.underline, kumbia_render::Underline::None);
        assert_eq!(look.ficha, kumbia_render::FichaLevel::Full);
        assert!(!look.breathe);
        assert_eq!(look.highlight, kumbia_render::HighlightMode::Full);
        assert_eq!(look.artwork_focus_x, 0.25);
        assert_eq!(look.artwork_focus_y, 0.75);
        assert_eq!(look.artwork_zoom, 1.5);
        assert_eq!(look.gradient.palette, "violeta");
    }

    #[test]
    fn normalize_params_migra_plantillas_chicha_a_gradiente() {
        let mut horizontal = Params {
            template: Some("T1_POLAROID".into()),
            format: "landscape".into(),
            ..Params::default()
        };
        normalize_params(&mut horizontal);
        assert_eq!(horizontal.template.as_deref(), Some("LYRICS_H_DER"));

        let mut vertical = Params {
            template: Some("T3".into()),
            format: "vertical".into(),
            ..Params::default()
        };
        normalize_params(&mut vertical);
        assert_eq!(vertical.template.as_deref(), Some("LYRICS_V"));

        let mut rb = Params {
            template: Some("RB".into()),
            format: "landscape".into(),
            ..Params::default()
        };
        normalize_params(&mut rb);
        assert_eq!(rb.template.as_deref(), Some("LYRICS_H_DER"));
    }

    #[test]
    fn el_encuadre_de_cada_formato_es_independiente() {
        let horizontal = Params {
            format: "landscape".into(),
            artwork_focus_x: 0.4,
            artwork_focus_y: 0.6,
            artwork_zoom: 1.2,
            artwork_h_focus_x: Some(0.2),
            artwork_h_focus_y: Some(0.8),
            artwork_h_zoom: Some(2.2),
            ..Params::default()
        };
        assert_eq!(
            params_apply::effective_framing(&horizontal),
            (0.2, 0.8, 2.2)
        );

        let vertical = Params {
            format: "vertical".into(),
            ..horizontal
        };
        assert_eq!(params_apply::effective_framing(&vertical), (0.4, 0.6, 1.2));
    }

    #[test]
    fn la_tipografia_y_el_fondo_elegidos_llegan_al_look() {
        let mut template = kumbia_render::embedded_template("LYRICS_H_DER").unwrap();
        let params = Params {
            lyric_size: 1.3,
            lyric_weight: "bold".into(),
            lyric_color: "#FFD166".into(),
            lyric_next_color: "#22D3EE".into(),
            highlight: "word".into(),
            lyric_align: "right".into(),
            lyric_line_height: 1.2,
            lyric_lines: 2,
            lyric_gap: 1.5,
            backdrop_palette: "manual".into(),
            backdrop_color: "#1B0B33".into(),
            backdrop_glow: "#FF7A29".into(),
            backdrop_intensity: 0.9,
            backdrop_direction: "horizontal".into(),
            ..Params::default()
        };
        apply_ui_params(&mut template, &params);

        let look = kumbia_render::manifest_look(&template);
        assert_eq!(look.lyric_layout.scale, 1.3);
        assert_eq!(look.lyric_layout.weight, kumbia_render::LyricWeight::Bold);
        assert_eq!(look.lyric_layout.color.as_deref(), Some("#FFD166"));
        assert_eq!(look.lyric_layout.next_color.as_deref(), Some("#22D3EE"));
        assert_eq!(look.highlight, kumbia_render::HighlightMode::Word);
        assert_eq!(look.lyric_layout.align, kumbia_core::TextAlign::Right);
        assert_eq!(look.lyric_layout.line_height, 1.2);
        assert_eq!(look.lyric_layout.lines, 2);
        assert_eq!(look.lyric_layout.gap, 1.5);
        assert_eq!(look.gradient.palette, "manual");
        assert_eq!(look.gradient.color.as_deref(), Some("#1B0B33"));
        assert_eq!(look.gradient.glow.as_deref(), Some("#FF7A29"));
        assert_eq!(look.gradient.intensity, 0.9);
        assert_eq!(
            look.gradient.direction,
            kumbia_render::GradientDirection::Horizontal
        );
    }

    #[test]
    fn el_resaltado_por_palabra_y_los_colores_llegan_al_look_en_todas_las_plantillas() {
        let params = Params {
            highlight: "word".into(),
            lyric_color: "#FF0000".into(),
            lyric_next_color: "#00FF00".into(),
            ..Params::default()
        };
        for item in kumbia_render::template_catalog() {
            if item.hidden || item.id == kumbia_render::ROCKOLA_TEMPLATE_ID {
                continue;
            }
            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &params);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(
                look.highlight,
                kumbia_render::HighlightMode::Word,
                "{}",
                item.id
            );
            assert_eq!(
                look.lyric_layout.color.as_deref(),
                Some("#FF0000"),
                "{}",
                item.id
            );
            assert_eq!(
                look.lyric_layout.next_color.as_deref(),
                Some("#00FF00"),
                "{}",
                item.id
            );
        }
    }

    #[test]
    fn el_grupo_de_pista_llega_al_look_en_todas_las_plantillas() {
        let params = Params {
            meta_group_x: 0.25,
            meta_group_y: -0.2,
            ..Params::default()
        };
        for item in kumbia_render::template_catalog() {
            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &params);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(look.meta_offset_x, 0.25, "{}", item.id);
            assert_eq!(look.meta_offset_y, -0.2, "{}", item.id);
        }
    }

    #[test]
    fn el_tamano_del_grupo_llega_al_look_en_todas_las_plantillas() {
        let params = Params {
            meta_group_scale: 2.0,
            ..Params::default()
        };
        for item in kumbia_render::template_catalog() {
            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &params);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(look.editorial.meta_group_scale, 2.0, "{}", item.id);
        }
    }

    #[test]
    fn los_ajustes_por_campo_llegan_al_look_en_todas_las_plantillas() {
        let mut overrides = kumbia_render::MetaOverrides::new();
        overrides.insert(
            kumbia_render::MetaField::Album,
            kumbia_render::MetaOverride {
                color: Some("#FF0000".into()),
            },
        );
        overrides.insert(
            kumbia_render::MetaField::Year,
            kumbia_render::MetaOverride {
                color: Some("#00FF00".into()),
            },
        );
        let params = Params {
            meta_overrides: overrides.clone(),
            ..Params::default()
        };
        for item in kumbia_render::template_catalog() {
            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &params);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(look.meta_overrides, overrides, "{}", item.id);
        }
    }

    #[test]
    fn el_color_del_texto_sobre_la_foto_llega_al_look_en_todas_las_plantillas() {
        let auto = Params::default();
        let custom = Params {
            photo_text_color: "#123456".into(),
            ..Params::default()
        };
        for item in kumbia_render::template_catalog() {
            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &auto);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(look.editorial.photo_text_color, None, "{}", item.id);

            let mut template = kumbia_render::embedded_template(&item.id)
                .unwrap_or_else(|_| panic!("falta la plantilla {}", item.id));
            apply_ui_params(&mut template, &custom);
            let look = kumbia_render::manifest_look(&template);
            assert_eq!(
                look.editorial.photo_text_color.as_deref(),
                Some("#123456"),
                "{}",
                item.id
            );
        }
    }

    #[test]
    fn la_paleta_editorial_llega_al_look_y_el_acento_pinta_la_letra() {
        let mut template = kumbia_render::embedded_template("EDITORIAL_H").unwrap();
        let params = Params {
            editorial_palette: "variacion_3".into(),
            editorial_show_artist: false,
            editorial_photo_text: "Cantante".into(),
            editorial_show_cover: false,
            editorial_cover_scale: 1.2,
            editorial_title_scale: 1.3,
            editorial_artist_scale: 0.8,
            editorial_timeline_scale: 1.2,
            editorial_meta_h_album: 1.1,
            editorial_meta_h_label: 0.9,
            editorial_meta_h_year: 1.2,
            meta_group_x: 0.2,
            meta_group_y: -0.15,
            end_screen_enabled: true,
            end_screen_duration: 8.0,
            end_screen_message: "Mira más".into(),
            end_screen_cta: "Suscríbete".into(),
            end_screen_show_zones: false,
            end_screen_transition: "cut".into(),
            end_screen_bg: "#112233".into(),
            lyric_weight: "black".into(),
            lyric_tracking: -2.5,
            ..Params::default()
        };
        apply_ui_params(&mut template, &params);

        let look = kumbia_render::manifest_look(&template);
        assert_eq!(look.editorial.background, "#13284A");
        assert_eq!(look.editorial.support, "#A8C8EA");
        assert_eq!(look.editorial.accent, "#FFC61A");
        assert_eq!(look.lyric_layout.color.as_deref(), Some("#FFC61A"));
        assert!(!look.editorial.show_artist);
        assert_eq!(look.editorial.photo_text.as_deref(), Some("Cantante"));
        assert!(!look.editorial.show_cover);
        assert_eq!(look.editorial.cover_scale, 1.2);
        assert_eq!(look.editorial.title_scale, 1.3);
        assert_eq!(look.editorial.artist_scale, 0.8);
        assert_eq!(look.editorial.timeline_scale, 1.2);
        assert_eq!(look.editorial.meta_scales, [1.1, 0.9, 1.2]);
        assert_eq!(look.meta_offset_x, 0.2);
        assert_eq!(look.meta_offset_y, -0.15);
        assert!(look.end_screen.enabled);
        assert_eq!(look.end_screen.duration_ms, 8_000);
        assert_eq!(look.end_screen.message, "Mira más");
        assert_eq!(look.end_screen.cta, "Suscríbete");
        assert!(!look.end_screen.show_zones);
        assert_eq!(
            look.end_screen.transition,
            kumbia_render::EndTransition::Cut
        );
        assert_eq!(look.end_screen.background, "#112233");
        assert_eq!(look.lyric_layout.weight, kumbia_render::LyricWeight::Black);
        assert_eq!(look.lyric_layout.tracking, -2.5);

        // Las escalas de metadatos son independientes por formato.
        let mut vertical = Params {
            format: "vertical".into(),
            editorial_meta_h_album: 0.8,
            editorial_meta_v_album: 1.4,
            editorial_meta_v_label: 0.7,
            editorial_meta_v_year: 1.1,
            ..Params::default()
        };
        let mut vertical_template = kumbia_render::embedded_template("EDITORIAL_V").unwrap();
        apply_ui_params(&mut vertical_template, &vertical);
        let vertical_look = kumbia_render::manifest_look(&vertical_template);
        assert_eq!(vertical_look.editorial.meta_scales, [1.4, 0.7, 1.1]);
        // La otra orientación conserva su valor almacenado.
        vertical.format = "landscape".into();
        let mut horizontal_template = kumbia_render::embedded_template("EDITORIAL_H").unwrap();
        apply_ui_params(&mut horizontal_template, &vertical);
        assert_eq!(
            kumbia_render::manifest_look(&horizontal_template)
                .editorial
                .meta_scales,
            [0.8, 1.0, 1.0]
        );
    }

    #[test]
    fn el_editorial_manual_usa_sus_tres_colores() {
        let mut template = kumbia_render::embedded_template("EDITORIAL_V").unwrap();
        let params = Params {
            editorial_palette: "manual".into(),
            editorial_bg: "#112233".into(),
            editorial_support: "#445566".into(),
            editorial_accent: "#778899".into(),
            ..Params::default()
        };
        apply_ui_params(&mut template, &params);

        let look = kumbia_render::manifest_look(&template);
        assert_eq!(look.editorial.background, "#112233");
        assert_eq!(look.editorial.support, "#445566");
        assert_eq!(look.editorial.accent, "#778899");
        assert_eq!(look.lyric_layout.color.as_deref(), Some("#778899"));
    }

    #[test]
    fn el_logo_sin_imagen_deja_que_la_plantilla_use_el_suyo() {
        let (logo, warning) = resolve_editorial_logo(None);
        assert!(logo.is_none());
        assert!(warning.is_none());
    }

    #[test]
    fn la_portada_elegida_gana_y_si_falta_cae_a_la_embebida() {
        let path = std::env::temp_dir().join(format!("kumbia-cover-{}.png", std::process::id()));
        std::fs::write(&path, [1u8, 2, 3, 4]).unwrap();
        let (artwork, warning) = resolve_artwork(path.to_str(), Some(&[9u8, 9, 9]));
        assert_eq!(artwork, Some(vec![1, 2, 3, 4]));
        assert!(warning.is_none());

        let (fallback, warning) =
            resolve_artwork(Some("no-existe-esta-portada.png"), Some(&[9u8, 9, 9]));
        assert_eq!(fallback, Some(vec![9, 9, 9]));
        assert!(warning.is_some());

        let (embedded, warning) = resolve_artwork(None, Some(&[7u8, 7]));
        assert_eq!(embedded, Some(vec![7, 7]));
        assert!(warning.is_none());

        let (hidden, warning) = resolve_song_artwork(path.to_str(), Some(&[9u8, 9, 9]), true);
        assert_eq!(hidden, None);
        assert!(warning.is_none());

        let (visible, warning) = resolve_song_artwork(None, Some(&[7u8, 7]), false);
        assert_eq!(visible, Some(vec![7, 7]));
        assert!(warning.is_none());

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn el_cierre_tiene_permiso_para_destruir_la_ventana() {
        // `onCloseRequested` destruye la ventana por dentro; sin este permiso
        // la X no cierra nada y el proceso queda vivo.
        let caps = include_str!("../capabilities/default.json");
        assert!(
            caps.contains("core:window:allow-destroy"),
            "falta core:window:allow-destroy en las capacidades"
        );
    }

    #[test]
    fn el_ffmpeg_descargado_esta_fijado_y_verificado() {
        assert!(
            FFMPEG_URL.contains("/autobuild-"),
            "la URL debe apuntar a una versión fija, no a latest"
        );
        assert!(
            !FFMPEG_URL.contains("/download/latest/"),
            "una URL móvil invalidaría el hash fijo"
        );
        assert_eq!(FFMPEG_SHA256.len(), 64);
        assert!(FFMPEG_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(FFMPEG_INSTALL_SCRIPT.contains("Get-FileHash"));
        assert!(FFMPEG_INSTALL_SCRIPT.contains("bin/ffmpeg\\.exe"));
        // El hook del instalador debe usar exactamente la misma URL y hash.
        let hook = include_str!("../installer-hooks.nsh");
        assert!(
            hook.contains(FFMPEG_URL),
            "el hook NSIS debe usar la URL fijada"
        );
        assert!(
            hook.contains(FFMPEG_SHA256),
            "el hook NSIS debe usar el mismo SHA-256"
        );
    }

    #[test]
    fn exportar_no_pisa_el_audio_su_sidecar_ni_su_respaldo() {
        let dir = std::env::temp_dir();
        let audio = dir.join(format!("kumbia-export-safe-{}.mp3", std::process::id()));
        let video = dir.join(format!("kumbia-export-safe-{}.mp4", std::process::id()));
        assert!(
            ensure_safe_session_output(&audio, &audio).is_err(),
            "el audio está protegido"
        );
        assert!(
            ensure_safe_session_output(&project_path(audio.to_str().unwrap()), &audio).is_err(),
            "el sidecar está protegido"
        );
        assert!(
            ensure_safe_session_output(&audio_backup_path(audio.to_str().unwrap()), &audio)
                .is_err(),
            "el respaldo está protegido"
        );
        assert!(
            ensure_safe_session_output(
                &std::path::PathBuf::from(format!("{}.kumbia-bak", audio.display())),
                &audio
            )
            .is_err(),
            "el respaldo heredado también está protegido"
        );
        assert!(
            ensure_safe_session_output(&video, &audio).is_ok(),
            "un video hermano es un destino válido"
        );
    }

    #[test]
    fn el_instalador_descarga_ffmpeg_y_no_lo_empaca() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf válido");
        assert_eq!(config["productName"].as_str(), Some("Lyric Maker"));
        assert_eq!(config["identifier"].as_str(), Some("com.lyricmaker.app"));
        assert!(
            config["plugins"]["updater"]["endpoints"][0]
                .as_str()
                .is_some_and(|url| url.contains("/lyric-maker/")),
            "el actualizador debe apuntar al repositorio renombrado"
        );
        let resources = config["bundle"]["resources"]
            .as_array()
            .expect("resources debe ser una lista");
        assert!(
            !resources
                .iter()
                .any(|item| item.as_str() == Some("bin/ffmpeg.exe")),
            "FFmpeg no debe viajar dentro del instalador"
        );
        assert!(
            resources
                .iter()
                .any(|item| item.as_str() == Some("install/install-ffmpeg.ps1")),
            "el instalador necesita el script de descarga"
        );
        assert_eq!(
            config["bundle"]["windows"]["nsis"]["installerHooks"].as_str(),
            Some("installer-hooks.nsh")
        );
    }

    #[test]
    fn la_csp_permite_el_ipc_binario() {
        // Sin connect-src, la WebView empaquetada bloquea el fetch al protocolo
        // ipc y cada fotograma cae al respaldo JSON (lento). En dev no hay CSP,
        // por eso solo se notaba en la app instalada.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf válido");
        let csp = config["app"]["security"]["csp"]
            .as_str()
            .expect("csp debe ser texto");
        assert!(
            csp.contains("connect-src ipc: http://ipc.localhost"),
            "la CSP debe permitir connect-src al protocolo ipc"
        );
    }
}
