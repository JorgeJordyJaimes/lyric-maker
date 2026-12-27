//! Acceso a la letra guardada en los tags del archivo de audio.
//!
//! **Este es el único módulo del sistema que escribe en archivos del usuario**,
//! y por eso concentra todas las garantías de integridad:
//!
//! - Se lee del campo estándar: `USLT` en MP3, `LYRICS` en FLAC, `©lyr` en MP4.
//!   `SYLT` es solo copia: nunca la única fuente.
//! - `lofty` mapea esos tres campos al mismo [`ItemKey::Lyrics`], así que la
//!   búsqueda es por clave exacta: un ítem de otro nombre jamás se lee como
//!   letra por accidente.
//! - La escritura es atómica: se edita una copia temporal, se relee y se
//!   verifica, y solo entonces se renombra sobre el original. El respaldo
//!   vive en la carpeta de respaldos que indique la app, nunca junto al
//!   audio; se reemplaza únicamente después de una escritura exitosa, nunca
//!   antes de validar: un intento fallido deja audio y respaldo anteriores
//!   intactos. [`FileStore::restore_backup`] recupera el audio desde ese
//!   respaldo.

use std::path::Path;

use std::path::PathBuf;

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag};

/// Contenedores de audio soportados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp3,
    Flac,
    M4a,
    Wav,
}

impl Container {
    /// Deduce el contenedor por extensión. `None` si no está soportado.
    pub fn from_path(path: &Path) -> Option<Self> {
        match path
            .extension()?
            .to_string_lossy()
            .to_ascii_lowercase()
            .as_str()
        {
            "mp3" => Some(Self::Mp3),
            "flac" => Some(Self::Flac),
            "m4a" | "mp4" => Some(Self::M4a),
            "wav" => Some(Self::Wav),
            _ => None,
        }
    }

    /// Nombre legible para la interfaz.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::M4a => "M4A",
            Self::Wav => "WAV",
        }
    }
}

/// Resultado de leer un archivo de audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInfo {
    /// Texto LRC tal cual está guardado, o `None` si el archivo no tiene letra.
    pub lrc: Option<String>,
    /// JSON con las líneas completas del editor (fines manuales incluidos).
    pub sync_json: Option<String>,
    /// Contenedor detectado.
    pub container: Container,
    /// Duración en milisegundos.
    pub duration_ms: i64,
    /// BPM declarado en el tag, si existe. Gobierna el latido de la nota.
    pub bpm: Option<u32>,
    /// Álbum o LP.
    pub album: Option<String>,
    /// Año de edición.
    pub year: Option<i32>,
    /// Sello discográfico.
    pub label: Option<String>,
    /// Número de catálogo.
    pub catalog: Option<String>,
    /// Portada embebida, tal cual, sin decodificar.
    pub artwork: Option<Vec<u8>>,
    /// Título tal como está en el tag, si existe.
    pub title: Option<String>,
    /// Artista tal como está en el tag, si existe.
    pub artist: Option<String>,
}

impl AudioInfo {
    /// Metadatos documentales para la ficha del video.
    pub fn meta(&self) -> kumbia_core::Meta {
        kumbia_core::Meta {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            year: self.year,
            label: self.label.clone(),
            catalog: self.catalog.clone(),
            bpm: self.bpm,
        }
    }
}

/// Contrato de acceso a tags.
///
/// Existe como trait para poder probar el resto del sistema con un doble en
/// memoria, sin tocar archivos reales.
pub trait LyricsStore {
    /// Lee la letra y los datos básicos de un archivo.
    fn read(&self, path: &Path) -> Result<AudioInfo, TagsError>;
}

/// Marca dentro del comentario que guarda las líneas completas del editor.
const SYNC_MARKER: &str = "KUMBIA_EDITOR:";

/// Tamaño máximo de la portada embebida que se retiene en memoria.
const MAX_EMBEDDED_ARTWORK_BYTES: usize = 32 * 1024 * 1024;

/// Implementación sobre `lofty`, que cubre ID3, Vorbis y MP4 con una sola API.
#[derive(Debug, Default, Clone, Copy)]
pub struct FileStore;

impl FileStore {
    /// Escribe la letra estándar y el JSON de tiempos en el audio.
    ///
    /// Atómico (ver el doc del módulo): se edita una copia temporal, se
    /// relee y se verifica lo escrito, y el respaldo (dentro de `backup_dir`)
    /// solo se reemplaza tras el éxito. El LRC va al tag estándar
    /// (USLT / LYRICS / ©lyr) para que otras apps lo lean; el JSON con los
    /// fines manuales va a un tag propio. Devuelve la ruta del respaldo.
    pub fn write_editor_tags(
        &self,
        path: &Path,
        lrc: &str,
        sync_json: Option<&str>,
        backup_dir: &Path,
    ) -> Result<PathBuf, TagsError> {
        if Container::from_path(path).is_none() {
            return Err(TagsError::UnsupportedContainer(path.display().to_string()));
        }
        replace_tags_atomically(
            path,
            backup_dir,
            move |mut tag| {
                if !tag.insert_text(ItemKey::Lyrics, lrc.to_string()) {
                    return Err(TagsError::Write(
                        "el formato no acepta el campo de letra".into(),
                    ));
                }
                if let Some(json) = sync_json {
                    let existing = tag.get_string(&ItemKey::Comment).unwrap_or("");
                    let kept = existing
                        .lines()
                        .filter(|line| !line.starts_with(SYNC_MARKER))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let mut comment = kept;
                    if !comment.is_empty() {
                        comment.push('\n');
                    }
                    comment.push_str(SYNC_MARKER);
                    comment.push_str(json);
                    if !tag.insert_text(ItemKey::Comment, comment) {
                        return Err(TagsError::Write(
                            "el formato no acepta el tag de tiempos".into(),
                        ));
                    }
                }
                Ok(tag)
            },
            move |tag| {
                if find_lyrics(tag).as_deref() != Some(lrc) {
                    return Err(TagsError::Write(
                        "la verificación de la letra escrita falló".into(),
                    ));
                }
                if let Some(json) = sync_json {
                    if find_sync_json(tag).as_deref() != Some(json) {
                        return Err(TagsError::Write(
                            "la verificación de los tiempos escritos falló".into(),
                        ));
                    }
                }
                Ok(())
            },
        )
    }

    /// Quita las marcas de tiempo de la letra guardada en el audio.
    ///
    /// Conserva el texto y los encabezados, elimina el JSON del editor con los
    /// fines y guarda un respaldo en `backup_dir`. Atómico, como
    /// [`FileStore::write_editor_tags`].
    pub fn clear_editor_timestamps(
        &self,
        path: &Path,
        backup_dir: &Path,
    ) -> Result<PathBuf, TagsError> {
        if Container::from_path(path).is_none() {
            return Err(TagsError::UnsupportedContainer(path.display().to_string()));
        }

        let tagged = Probe::open(path)
            .map_err(|e| TagsError::Read(e.to_string()))?
            .read()
            .map_err(|e| TagsError::Read(e.to_string()))?;

        let tag = tagged
            .primary_tag()
            .cloned()
            .or_else(|| tagged.first_tag().cloned())
            .ok_or(TagsError::NoLyrics)?;

        let lrc = find_lyrics(&tag).ok_or(TagsError::NoLyrics)?;
        let plain = kumbia_core::lrc::strip_timestamps(&lrc);
        let comment = tag.get_string(&ItemKey::Comment).unwrap_or("").to_string();
        let has_sync = comment.lines().any(|line| line.starts_with(SYNC_MARKER));

        if plain == lrc && !has_sync {
            return Err(TagsError::NoTimestamps);
        }

        let plain_check = plain.clone();
        replace_tags_atomically(
            path,
            backup_dir,
            move |mut tag| {
                if !tag.insert_text(ItemKey::Lyrics, plain) {
                    return Err(TagsError::Write(
                        "el formato no acepta el campo de letra".into(),
                    ));
                }
                if has_sync {
                    let kept = comment
                        .lines()
                        .filter(|line| !line.starts_with(SYNC_MARKER))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if kept.is_empty() {
                        tag.remove_key(&ItemKey::Comment);
                    } else if !tag.insert_text(ItemKey::Comment, kept) {
                        return Err(TagsError::Write(
                            "el formato no acepta el tag de tiempos".into(),
                        ));
                    }
                }
                Ok(tag)
            },
            move |tag| {
                if find_lyrics(tag).as_deref() != Some(plain_check.as_str()) {
                    return Err(TagsError::Write(
                        "la verificación de la letra escrita falló".into(),
                    ));
                }
                if find_sync_json(tag).is_some() {
                    return Err(TagsError::Write(
                        "los tiempos siguen en el audio tras borrarlos".into(),
                    ));
                }
                Ok(())
            },
        )
    }

    /// Restaura el audio desde su respaldo en `backup_dir`.
    ///
    /// Verifica primero que el respaldo se pueda leer como audio soportado;
    /// la sustitución es un rename sobre temporal, así que un fallo a mitad
    /// no deja el original a medias. El respaldo se conserva tal cual.
    pub fn restore_backup(&self, path: &Path, backup_dir: &Path) -> Result<(), TagsError> {
        if Container::from_path(path).is_none() {
            return Err(TagsError::UnsupportedContainer(path.display().to_string()));
        }
        let backup = backup_path(path, backup_dir);
        if !backup.exists() {
            return Err(TagsError::Write(format!(
                "no hay respaldo en {}",
                backup.display()
            )));
        }
        // El respaldo no lleva extensión de audio: el formato se adivina del
        // contenido, no del nombre.
        let file = std::fs::File::open(&backup)
            .map_err(|e| TagsError::Write(format!("el respaldo no se puede leer: {e}")))?;
        lofty::probe::Probe::new(std::io::BufReader::new(file))
            .guess_file_type()
            .map_err(|e| TagsError::Write(format!("el respaldo no se puede leer: {e}")))?
            .read()
            .map_err(|e| TagsError::Write(format!("el respaldo no se puede leer: {e}")))?;

        let tmp = unique_sibling(path, "restore-");
        let result: Result<(), TagsError> = (|| {
            std::fs::copy(&backup, &tmp).map_err(|e| TagsError::Write(e.to_string()))?;
            sync_file(&tmp)?;
            std::fs::rename(&tmp, path).map_err(|e| TagsError::Write(e.to_string()))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

static TEMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Clave estable de un audio para nombrar sus archivos de la app (respaldo,
/// proyecto) sin chocar entre canciones con el mismo nombre en carpetas
/// distintas. Incluye un resumen del nombre legible y un hash determinista de
/// la ruta absoluta.
pub fn audio_key(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut normalized = absolute.to_string_lossy().into_owned();
    if cfg!(windows) {
        normalized = normalized.to_lowercase();
    }
    let mut first = 0xcbf2_9ce4_8422_2325u64;
    let mut second = 0x8422_2325_cbf2_9ce4u64;
    for byte in normalized.as_bytes() {
        first ^= u64::from(*byte);
        first = first.wrapping_mul(0x0000_0100_0000_01b3);
        second = (second ^ u64::from(*byte))
            .rotate_left(5)
            .wrapping_mul(0x0000_0100_0000_01b3);
    }
    let stem: String = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("audio")
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let stem = stem.trim_matches('_');
    let stem = if stem.is_empty() { "audio" } else { stem };
    format!("{stem}-{first:016x}{second:016x}")
}

/// Ruta del respaldo estable de un audio dentro de la carpeta de respaldos.
pub fn backup_path(path: &Path, backup_dir: &Path) -> PathBuf {
    backup_dir.join(format!("{}.bak", audio_key(path)))
}

/// Archivo temporal único junto al audio (mismo directorio y volumen),
/// **conservando la extensión**: lofty determina el formato por ella.
/// (`tema.mp3` → `tema.kumbia-tmp-<pid>-<n>.mp3`).
fn unique_sibling(path: &Path, marker: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "kumbia".to_string());
    let suffix = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    path.with_file_name(format!(
        "{stem}.kumbia-{marker}{}-{}{suffix}",
        std::process::id(),
        n
    ))
}

fn sync_file(path: &Path) -> Result<(), TagsError> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| TagsError::Write(e.to_string()))?;
    file.sync_all().map_err(|e| TagsError::Write(e.to_string()))
}

/// En ID3v2.3, una portada sin descripción hace que lofty escriba un único
/// byte nulo como terminador de UTF-16. Eso deja el APIC ilegible al releerlo
/// y Windows Explorer pierde la miniatura. Un texto breve evita el fallo sin
/// tocar los bytes de la imagen.
fn ensure_picture_description(tag: &mut Tag) {
    let pictures = tag.pictures().to_vec();
    for (index, mut picture) in pictures.into_iter().enumerate() {
        if picture.description().map_or(true, str::is_empty) {
            picture.set_description(Some("Cover".into()));
            tag.set_picture(index, picture);
        }
    }
}

/// Edita los tags sobre una copia temporal del audio, la verifica releyéndola
/// y la promueve con rename. El respaldo se prepara dentro de `backup_dir` y
/// se reemplaza solo después de la promoción: cualquier fallo previo deja
/// audio y respaldo anteriores intactos. Devuelve la ruta del respaldo.
fn replace_tags_atomically(
    path: &Path,
    backup_dir: &Path,
    transform: impl FnOnce(Tag) -> Result<Tag, TagsError>,
    verify: impl FnOnce(&Tag) -> Result<(), TagsError>,
) -> Result<PathBuf, TagsError> {
    let tmp = unique_sibling(path, "tmp-");
    let prepared: Result<(), TagsError> = (|| {
        std::fs::copy(path, &tmp).map_err(|e| TagsError::Write(e.to_string()))?;
        let mut tagged = Probe::open(&tmp)
            .map_err(|e| TagsError::Write(e.to_string()))?
            .read()
            .map_err(|e| TagsError::Write(e.to_string()))?;
        let tag = tagged
            .primary_tag()
            .cloned()
            .or_else(|| tagged.first_tag().cloned())
            .unwrap_or_else(|| Tag::new(tagged.primary_tag_type()));
        let tag = transform(tag)?;
        let mut tag = tag;
        ensure_picture_description(&mut tag);
        tagged.insert_tag(tag);
        // Windows Explorer muestra la portada incrustada (miniatura del MP3)
        // con ID3v2.3; lofty escribe ID3v2.4 por defecto y el Explorador dejaba
        // de ver la imagen como vista previa aunque el APIC siguiera ahí.
        let mut options = WriteOptions::new();
        options.use_id3v23(true);
        tagged
            .save_to_path(&tmp, options)
            .map_err(|e| TagsError::Write(e.to_string()))?;

        let check = Probe::open(&tmp)
            .map_err(|e| TagsError::Write(e.to_string()))?
            .read()
            .map_err(|e| TagsError::Write(e.to_string()))?;
        let check_tag = check
            .primary_tag()
            .or_else(|| check.first_tag())
            .ok_or_else(|| {
                TagsError::Write("el archivo temporal quedó sin tags al verificar".into())
            })?;
        verify(check_tag)?;
        sync_file(&tmp)
    })();
    if let Err(e) = prepared {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    // Respaldo en espera dentro de `backup_dir`: su promoción ocurre solo tras
    // el rename bueno, así un intento fallido no destruye el respaldo anterior.
    let backup = backup_path(path, backup_dir);
    let counter = TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stage = backup_dir.join(format!("respaldo-{}-{counter}.tmp", std::process::id()));
    let staged: Result<(), TagsError> = (|| {
        std::fs::create_dir_all(backup_dir)
            .map_err(|e| TagsError::Write(format!("respaldo {}: {e}", backup.display())))?;
        std::fs::copy(path, &stage)
            .map_err(|e| TagsError::Write(format!("respaldo {}: {e}", backup.display())))?;
        sync_file(&stage)
    })();
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&stage);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&stage);
        return Err(TagsError::Write(e.to_string()));
    }
    // Si la promoción falla, el audio nuevo ya es válido y el respaldo
    // anterior sigue en su sitio; no hay nada que recuperar.
    if std::fs::rename(&stage, &backup).is_err() {
        let _ = std::fs::remove_file(&stage);
    }
    Ok(backup)
}

impl LyricsStore for FileStore {
    fn read(&self, path: &Path) -> Result<AudioInfo, TagsError> {
        let container = Container::from_path(path)
            .ok_or_else(|| TagsError::UnsupportedContainer(path.display().to_string()))?;

        let tagged = Probe::open(path)
            .map_err(|e| TagsError::Read(e.to_string()))?
            .read()
            .map_err(|e| TagsError::Read(e.to_string()))?;

        let duration_ms = tagged
            .properties()
            .duration()
            .as_millis()
            .min(i64::MAX as u128) as i64;

        let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

        let lrc = tag.and_then(find_lyrics);
        let sync_json = tag.and_then(find_sync_json);
        let bpm = tag.and_then(find_bpm);
        let title = tag.and_then(|t| t.get_string(&ItemKey::TrackTitle).map(str::to_string));
        let artist = tag.and_then(|t| t.get_string(&ItemKey::TrackArtist).map(str::to_string));
        let album = tag.and_then(|t| t.get_string(&ItemKey::AlbumTitle).map(str::to_string));
        let label = tag.and_then(|t| {
            t.get_string(&ItemKey::Label)
                .or_else(|| t.get_string(&ItemKey::Publisher))
                .map(str::to_string)
        });
        let catalog = tag.and_then(|t| t.get_string(&ItemKey::CatalogNumber).map(str::to_string));
        let year = tag.and_then(find_year);
        // Cota defensiva: la portada embebida se retiene en memoria durante
        // toda la sesión; una imagen descomunal no debe entrar sin límite.
        let artwork = tag.and_then(|t| {
            t.pictures()
                .first()
                .filter(|p| p.data().len() <= MAX_EMBEDDED_ARTWORK_BYTES)
                .map(|p| p.data().to_vec())
        });

        Ok(AudioInfo {
            lrc,
            sync_json,
            container,
            duration_ms,
            bpm,
            album,
            year,
            label,
            catalog,
            artwork,
            title,
            artist,
        })
    }
}

/// Lee el JSON de tiempos del comentario reservado, si existe.
fn find_sync_json(tag: &Tag) -> Option<String> {
    for item in tag.items() {
        if *item.key() != ItemKey::Comment {
            continue;
        }
        let ItemValue::Text(text) = item.value() else {
            continue;
        };
        for line in text.lines() {
            if let Some(json) = line.strip_prefix(SYNC_MARKER) {
                if !json.trim().is_empty() {
                    return Some(json.to_string());
                }
            }
        }
    }
    None
}

/// Busca la letra entre los ítems del tag.
///
/// `lofty` mapea `USLT`, `LYRICS` y `©lyr` al mismo [`ItemKey::Lyrics`], así que
/// no hace falta adivinar el nombre por contenedor. Si hay varias, gana la
/// primera que contenga corchetes, que es la sincronizada.
fn find_lyrics(tag: &Tag) -> Option<String> {
    let mut fallback: Option<String> = None;

    for item in tag.items() {
        if *item.key() != ItemKey::Lyrics {
            continue;
        }
        let ItemValue::Text(text) = item.value() else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if text.contains('[') {
            return Some(text.clone());
        }
        fallback.get_or_insert_with(|| text.clone());
    }

    fallback
}

/// Lee el BPM del tag.
///
/// `lofty` lo expone como entero o como texto según el contenedor, así que se
/// prueban ambas formas y se acepta `104` o `104.0`. Un frame **binario** se
/// descarta: formatear su `Debug` y barrer los dígitos podía fabricar un BPM
/// (p. ej. el byte `104` → "104") desde basura de un tag malformado, y ese
/// número falso gobierna el latido de la nota.
fn find_bpm(tag: &Tag) -> Option<u32> {
    for item in tag.items() {
        if *item.key() != ItemKey::IntegerBpm {
            continue;
        }
        let ItemValue::Text(raw) = item.value() else {
            continue;
        };
        let digits: String = raw
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(bpm) = digits.parse::<u32>() {
            if (20..=300).contains(&bpm) {
                return Some(bpm);
            }
        }
    }
    None
}

/// Lee el año de `TYER` o de la fecha de grabación (`TDRC`).
///
/// Igual que el BPM: un frame binario se descarta en vez de fabricar un año
/// a partir de sus bytes.
fn find_year(tag: &Tag) -> Option<i32> {
    for item in tag.items() {
        if *item.key() != ItemKey::Year && *item.key() != ItemKey::RecordingDate {
            continue;
        }
        let ItemValue::Text(raw) = item.value() else {
            continue;
        };
        let digits: String = raw
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take(4)
            .collect();
        if let Ok(year) = digits.parse::<i32>() {
            if (1900..=2100).contains(&year) {
                return Some(year);
            }
        }
    }
    None
}

/// Errores de acceso a tags.
#[derive(Debug, thiserror::Error)]
pub enum TagsError {
    #[error("contenedor no soportado: {0}")]
    UnsupportedContainer(String),
    #[error("no se pudo leer el archivo: {0}")]
    Read(String),
    #[error("no se pudo escribir el archivo: {0}")]
    Write(String),
    #[error("el archivo no contiene un tag de letra reconocible")]
    NoLyrics,
    #[error("el audio no tiene tiempos que borrar")]
    NoTimestamps,
    #[error("no implementado todavía")]
    NotImplemented,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_backup_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kumbia-tags-backups-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn la_clave_del_audio_distingue_canciones_homonimas_en_otra_carpeta() {
        let a = audio_key(Path::new("carpeta_a/tema.mp3"));
        let b = audio_key(Path::new("carpeta_b/tema.mp3"));
        assert_ne!(a, b);
        assert_eq!(a, audio_key(Path::new("carpeta_a/tema.mp3")));
        assert!(a.starts_with("tema-"));
    }

    #[test]
    fn deduce_contenedor() {
        assert_eq!(
            Container::from_path(Path::new("a/b/cancion.MP3")),
            Some(Container::Mp3)
        );
        assert_eq!(
            Container::from_path(Path::new("tema.flac")),
            Some(Container::Flac)
        );
        assert_eq!(Container::from_path(Path::new("tema.ogg")), None);
    }

    #[test]
    fn escribe_y_lee_letra_y_json_del_editor_si_hay_fixture() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let temp =
            std::env::temp_dir().join(format!("kumbia-tags-editor-{}.mp3", std::process::id()));
        std::fs::copy(source, &temp).unwrap();

        let lrc = "[00:01.00] Hola\n[00:03.00] Mundo\n";
        let json = r#"[{"text":"Hola","start_ms":1000,"end_ms":2500,"blank":false}]"#;
        let backups = test_backup_dir("editor");
        let backup = FileStore
            .write_editor_tags(&temp, lrc, Some(json), &backups)
            .expect("debe escribir los tags");
        assert!(backup.exists(), "falta el respaldo");
        assert!(backup.starts_with(&backups));

        let info = FileStore.read(&temp).expect("debe releer");
        assert_eq!(info.lrc.as_deref(), Some(lrc));
        assert_eq!(info.sync_json.as_deref(), Some(json));

        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_dir_all(backups);
    }

    #[test]
    fn borra_los_tiempos_del_audio_y_deja_el_texto() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let temp =
            std::env::temp_dir().join(format!("kumbia-tags-clear-{}.mp3", std::process::id()));
        std::fs::copy(source, &temp).unwrap();

        let lrc = "[ar:Cielo]\n[00:01.00] Hola\n[00:03.00] ♪\n\n[00:05.00] Mundo\n";
        let json = r#"[{"text":"Hola","start_ms":1000,"end_ms":2500,"blank":false}]"#;
        let backups = test_backup_dir("clear");
        FileStore
            .write_editor_tags(&temp, lrc, Some(json), &backups)
            .expect("debe escribir los tags");

        let backup = FileStore
            .clear_editor_timestamps(&temp, &backups)
            .expect("debe borrar los tiempos");
        assert!(backup.exists(), "falta el respaldo");
        assert!(backup.starts_with(&backups));

        let info = FileStore.read(&temp).expect("debe releer");
        assert_eq!(info.lrc.as_deref(), Some("[ar:Cielo]\nHola\n♪\n\nMundo\n"));
        assert_eq!(info.sync_json, None);

        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_dir_all(backups);
    }

    #[test]
    fn lee_los_fixtures_reales_si_existen() {
        // Los fixtures del usuario no se versionan: la prueba se salta si no están.
        let dir = Path::new("../../fixtures");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };

        let mut checked = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if Container::from_path(&path) != Some(Container::Mp3) {
                continue;
            }
            let info = FileStore.read(&path).expect("el fixture debe leerse");
            let lrc = info
                .lrc
                .expect("los fixtures del usuario tienen letra sincronizada");
            assert!(info.duration_ms > 0);
            assert!(lrc.contains('['));

            let doc = kumbia_core::lrc::parse(&lrc);
            assert!(!doc.is_empty());
            assert_eq!(kumbia_core::lrc::apply_timestamps(&lrc, &doc), lrc);
            checked += 1;
        }
        println!("fixtures verificados: {checked}");
    }

    /// Primer MP3 de `fixtures/` (los del usuario no se versionan; sin
    /// fixture la prueba se salta, como las demás de este módulo).
    fn fixture_mp3() -> Option<PathBuf> {
        let dir = Path::new("../../fixtures");
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| Container::from_path(path) == Some(Container::Mp3))
            .collect();
        paths.sort();
        let found = paths.into_iter().next()?;
        println!("fixture real: {}", found.display());
        Some(found)
    }

    #[test]
    fn escribir_tags_no_deja_residuos_en_la_carpeta_del_audio() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let dir = std::env::temp_dir().join(format!("kumbia-tags-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("cancion.mp3");
        std::fs::copy(source, &audio).unwrap();
        let backups = test_backup_dir("clean");

        let lrc = "[00:01.00] Hola\n";
        let json = r#"[{"text":"Hola","start_ms":1000,"blank":false}]"#;
        let backup = FileStore
            .write_editor_tags(&audio, lrc, Some(json), &backups)
            .expect("debe escribir los tags");
        assert!(backup.exists());
        assert!(backup.starts_with(&backups));

        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["cancion.mp3".to_string()],
            "la carpeta del audio solo debe tener el audio"
        );

        FileStore
            .clear_editor_timestamps(&audio, &backups)
            .expect("debe borrar los tiempos");
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec!["cancion.mp3".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(backups);
    }

    #[test]
    fn una_escritura_fallida_conserva_el_audio_y_el_respaldo_anterior() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let temp =
            std::env::temp_dir().join(format!("kumbia-tags-fail-{}.mp3", std::process::id()));
        let backups = test_backup_dir("fail");
        std::fs::create_dir_all(&backups).unwrap();
        let backup = backup_path(&temp, &backups);
        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_file(&backup);
        std::fs::copy(source, &temp).unwrap();

        // Un respaldo bueno previo (centinela) y un audio corrupto: la
        // escritura debe fallar sin tocar ni el audio ni el centinela.
        std::fs::write(&backup, b"respaldo bueno previo").unwrap();
        let corrupto = temp.with_extension("corrupto.mp3");
        std::fs::write(&corrupto, b"esto no es un mp3").unwrap();
        let corrupto_bak = backup_path(&corrupto, &backups);

        let result = FileStore.write_editor_tags(&corrupto, "[00:01.00] Hola\n", None, &backups);
        assert!(result.is_err(), "un audio corrupto debe fallar: {result:?}");
        assert_eq!(
            std::fs::read(&corrupto).unwrap(),
            b"esto no es un mp3",
            "el audio fallido no se toca"
        );
        assert!(
            !corrupto_bak.exists(),
            "un intento fallido no crea ni reemplaza el respaldo"
        );

        // Y el respaldo centinela del archivo bueno sigue intacto.
        assert_eq!(std::fs::read(&backup).unwrap(), b"respaldo bueno previo");

        // Sin temporales huerfanos de la escritura fallida.
        let stem = corrupto.file_name().unwrap().to_string_lossy().into_owned();
        let leftovers: Vec<_> = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&stem) && name.contains("kumbia-tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "quedan temporales: {leftovers:?}");

        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_file(&corrupto);
        let _ = std::fs::remove_dir_all(backups);
    }

    #[test]
    fn conserva_id3v23_tras_escribir_la_letra() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let temp =
            std::env::temp_dir().join(format!("kumbia-tags-explorer-{}.mp3", std::process::id()));
        let backup = test_backup_dir("explorer");
        std::fs::copy(source, &temp).unwrap();
        let before = std::fs::read(&temp).unwrap();
        assert_eq!(&before[..4], b"ID3\x03", "el fixture debe ser ID3v2.3");
        let cover_before = FileStore.read(&temp).expect("leer fixture").artwork;
        assert!(cover_before.is_some(), "el fixture debe traer portada");

        let lrc = "[00:01.00] Hola\n";
        FileStore
            .write_editor_tags(&temp, lrc, None, &backup)
            .expect("debe escribir la letra");

        let raw = std::fs::read(&temp).unwrap();
        assert_eq!(
            &raw[..4],
            b"ID3\x03",
            "debe conservar ID3v2.3 para que el Explorador muestre la portada"
        );
        let info = FileStore.read(&temp).expect("releer");
        assert_eq!(info.lrc.as_deref(), Some(lrc));
        assert_eq!(info.artwork, cover_before, "la portada debe seguir intacta");

        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_dir_all(backup);
    }

    #[test]
    fn restaurar_el_respaldo_vuelve_a_la_letra_anterior() {
        let Some(source) = fixture_mp3() else {
            return;
        };
        let source = &source;
        let temp =
            std::env::temp_dir().join(format!("kumbia-tags-restore-{}.mp3", std::process::id()));
        let _ = std::fs::remove_file(&temp);
        std::fs::copy(source, &temp).unwrap();

        let lrc_v1 = "[00:01.00] Primera\n";
        let lrc_v2 = "[00:02.00] Segunda\n";
        let backups = test_backup_dir("restore");
        FileStore
            .write_editor_tags(&temp, lrc_v1, None, &backups)
            .expect("primera escritura");
        let backup = FileStore
            .write_editor_tags(&temp, lrc_v2, None, &backups)
            .expect("segunda escritura");

        assert_eq!(
            FileStore.read(&temp).expect("releer v2").lrc.as_deref(),
            Some(lrc_v2)
        );

        FileStore
            .restore_backup(&temp, &backups)
            .expect("restaurar");

        assert_eq!(
            FileStore
                .read(&temp)
                .expect("releer restaurado")
                .lrc
                .as_deref(),
            Some(lrc_v1),
            "restaurar vuelve al estado respaldado"
        );
        assert!(backup.exists(), "el respaldo se conserva tras restaurar");

        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_dir_all(backups);
    }
}
