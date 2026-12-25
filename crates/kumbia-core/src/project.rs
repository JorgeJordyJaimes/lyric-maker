//! Modelo de proyecto: lo que el usuario guarda y el motor consume.

use serde::{Deserialize, Serialize};

use crate::lyrics::LyricDoc;
use crate::PROJECT_SCHEMA;

/// Tipo de pieza que produce el proyecto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    /// Tema con letra, 16:9, 3–5 minutos.
    Lyric,
    /// Short vertical, 9:16, fragmento de 30–60 segundos.
    Short,
    /// Rockola de 30–45 minutos con varias canciones.
    Rockola,
    /// Mix de DJ multicámara, sin letra.
    Mix,
}

/// Referencia al audio del proyecto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioRef {
    /// Ruta absoluta en la máquina que lo creó, solo informativa.
    pub path: String,
    /// Duración en milisegundos, medida al importar.
    pub duration_ms: i64,
}

/// Metadatos documentales que alimentan la ficha del video.
///
/// Todos los campos son opcionales a propósito: la música de nicho suele venir
/// incompleta y la plantilla debe reacomodarse sin dejar huecos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// Título de la canción. Es el dato principal del formato vertical.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i32>,
    pub label: Option<String>,
    pub catalog: Option<String>,
    pub bpm: Option<u32>,
}

impl Meta {
    /// Indica si no hay ningún dato que mostrar.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.artist.is_none()
            && self.album.is_none()
            && self.year.is_none()
            && self.label.is_none()
            && self.catalog.is_none()
            && self.bpm.is_none()
    }
}

/// CRF de exportación. Más bajo que el de la vista previa: el MP4 se ve en
/// televisores y no debe perder detalle en logos, texto pequeño ni degradados.
pub const EXPORT_CRF: u8 = 16;

/// Parámetros de exportación.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderSpec {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Calidad de x264. `EXPORT_CRF` es el valor por defecto del proyecto.
    pub crf: u8,
}

impl Default for RenderSpec {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 60,
            crf: EXPORT_CRF,
        }
    }
}

impl RenderSpec {
    /// Especificación por defecto para un short vertical.
    pub fn vertical() -> Self {
        Self {
            width: 1080,
            height: 1920,
            ..Self::default()
        }
    }

    /// Cantidad total de fotogramas para una duración dada.
    pub fn frame_count(&self, duration_ms: i64) -> u64 {
        if duration_ms <= 0 || self.fps == 0 {
            return 0;
        }
        (duration_ms as u128 * self.fps as u128 / 1000) as u64
    }
}

/// Identificador y parámetros de la plantilla elegida.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRef {
    /// Identificador de la plantilla (p. ej. `LYRICS_H_DER`, `ROCKOLA_ARTISTA`).
    pub id: String,
    /// Parámetros expuestos, ya resueltos. Lo que no esté acá usa el valor por
    /// defecto declarado en el manifiesto.
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
}

/// Un proyecto completo, tal como se guarda en disco.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Versión del esquema. Debe ser menor o igual a [`PROJECT_SCHEMA`].
    pub schema: u32,
    pub kind: PieceKind,
    pub audio: AudioRef,
    pub lyrics: LyricDoc,
    #[serde(default)]
    pub meta: Meta,
    pub template: TemplateRef,
    pub render: RenderSpec,
    /// Ruta relativa del artwork dentro de la carpeta del proyecto.
    #[serde(default)]
    pub artwork: Option<String>,
    /// Ruta relativa del recorte del artista (PNG con alfa).
    #[serde(default)]
    pub cutout: Option<String>,
}

impl Project {
    /// Valida que el proyecto se pueda cargar con esta versión del código.
    ///
    /// Se rechaza el futuro en lugar de adivinar: un proyecto creado por una
    /// versión más nueva puede tener campos cuyo significado desconocemos, y
    /// abrirlo con pérdida sería peor que no abrirlo.
    pub fn validate(&self) -> Result<(), ProjectError> {
        if self.schema > PROJECT_SCHEMA {
            return Err(ProjectError::SchemaTooNew {
                found: self.schema,
                supported: PROJECT_SCHEMA,
            });
        }
        if self.audio.duration_ms <= 0 {
            return Err(ProjectError::InvalidAudio);
        }
        Ok(())
    }
}

/// Errores de dominio del proyecto.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProjectError {
    #[error("el proyecto usa el esquema {found} y esta versión solo entiende hasta {supported}")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("el audio del proyecto no tiene una duración válida")]
    InvalidAudio,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> Project {
        Project {
            schema: PROJECT_SCHEMA,
            kind: PieceKind::Lyric,
            audio: AudioRef {
                path: "song.mp3".into(),
                duration_ms: 245_000,
            },
            lyrics: LyricDoc::default(),
            meta: Meta::default(),
            template: TemplateRef {
                id: "T1".into(),
                params: Default::default(),
            },
            render: RenderSpec::default(),
            artwork: None,
            cutout: None,
        }
    }

    #[test]
    fn proyecto_valido_pasa() {
        assert!(minimal().validate().is_ok());
    }

    #[test]
    fn esquema_futuro_se_rechaza() {
        let mut p = minimal();
        p.schema = PROJECT_SCHEMA + 1;
        assert!(matches!(
            p.validate(),
            Err(ProjectError::SchemaTooNew { .. })
        ));
    }

    #[test]
    fn audio_sin_duracion_se_rechaza() {
        let mut p = minimal();
        p.audio.duration_ms = 0;
        assert_eq!(p.validate(), Err(ProjectError::InvalidAudio));
    }

    #[test]
    fn cuenta_de_fotogramas() {
        let spec = RenderSpec::default();
        assert_eq!(spec.frame_count(1_000), 60);
        assert_eq!(spec.frame_count(45 * 60 * 1000), 162_000);
        assert_eq!(spec.frame_count(0), 0);
    }

    #[test]
    fn la_exportacion_prioriza_calidad_sobre_tamano() {
        assert_eq!(RenderSpec::default().crf, EXPORT_CRF);
        assert_eq!(EXPORT_CRF, 16);
    }
}
