//! Motor de fotogramas.
//!
//! Orquesta el render en cinco pasadas (ver `docs/arquitectura/21-motor-de-render.md`):
//!
//! 1. **Resolver** el proyecto y la plantilla a un [`RenderPlan`].
//! 2. **Rasterizar** las capas estáticas (delegado a `kumbia-paint`).
//! 3. **Precomponer** el fondo en un solo bitmap.
//! 4. **Producir** fotogramas en paralelo, en orden.
//! 5. **Codificar** con FFmpeg por stdin.
//!
//! Regla de oro del módulo: **los fotogramas nunca se reordenan**. Varios hilos
//! pueden pintar a la vez, pero el escritor entrega estrictamente en secuencia.
//! Sin eso, el video sale con temblores que nadie sabe explicar.

use kumbia_core::{Project, RenderSpec};
use thiserror::Error;

pub mod atomic_write;
pub mod end_screen_assets;
pub mod families;
pub mod fonts;
pub mod overrides;
pub mod pipeline;
pub mod renderer;
pub mod skin;
pub mod templates;
pub mod waveform;

pub use atomic_write::atomic_write;
pub use families::{family_by_id, family_specs, FamilySpec};
pub use fonts::{font_catalog, resolve_lyric_font, FontCatalog, FontOption, LyricFont};
pub use kumbia_paint::Raster;
pub use pipeline::{
    ffmpeg_binary, hide_console_window, managed_ffmpeg_path, manifest_look, render, render_rockola,
    renderer_from_look, ManifestLook, RenderJob, RenderStats, RockolaJob,
};
pub use renderer::FichaLevel;
pub use renderer::Renderer;
pub use renderer::{
    editorial_palette, editorial_palettes, EditorialPalette, EditorialStyle, EndScreenKind,
    EndScreenStyle, EndTransition, EDITORIAL_PALETTES,
};
pub use renderer::{GradientDirection, GradientStyle, HighlightMode, LyricLayout, LyricWeight};
pub use renderer::{Look, LyricStyle, Palette, Underline, PALETTES};
pub use renderer::{MetaField, MetaOverride, MetaOverrides};
pub use renderer::{RockolaCueView, RockolaSegmentView};
pub use skin::Skin;
pub use templates::{
    embedded_template, rockola_template_catalog, rockola_template_id, template_catalog,
    RockolaTemplateOption, TemplateOption, LEGACY_ROCKOLA_TEMPLATE_ID,
    ROCKOLA_EDITORIAL_TEMPLATE_ID, ROCKOLA_PERFIL_TEMPLATE_ID, ROCKOLA_TEMPLATE_ID,
};

/// Plan inmutable que describe cómo se dibuja un proyecto.
///
/// Se calcula una vez. Si cambia el proyecto o la plantilla, se recalcula. El
/// bucle de fotogramas solo lee de acá.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderPlan {
    pub spec: RenderSpec,
    /// Duración total en milisegundos.
    pub duration_ms: i64,
    /// Fotogramas a producir.
    pub frame_count: u64,
    /// Identificador de la plantilla aplicada.
    pub template_id: String,
}

impl RenderPlan {
    /// Construye el plan a partir de un proyecto validado.
    pub fn from_project(project: &Project) -> Result<Self, RenderError> {
        project
            .validate()
            .map_err(|e| RenderError::InvalidProject(e.to_string()))?;
        Ok(Self {
            spec: project.render.clone(),
            duration_ms: project.audio.duration_ms,
            frame_count: project.render.frame_count(project.audio.duration_ms),
            template_id: project.template.id.clone(),
        })
    }

    /// Instante en milisegundos del fotograma `index`.
    pub fn time_of(&self, index: u64) -> i64 {
        if self.spec.fps == 0 {
            return 0;
        }
        (index as i128 * 1000 / self.spec.fps as i128) as i64
    }

    /// Estimación del tiempo de render para planificar la UI.
    pub fn estimated_seconds(&self, frames_per_second: f32) -> f32 {
        if frames_per_second <= 0.0 {
            return 0.0;
        }
        self.frame_count as f32 / frames_per_second
    }

    /// Reserva el búfer de un fotograma de salida.
    ///
    /// Se asigna una vez y se reutiliza durante todo el render: reservar 81.000
    /// búferes de 8 MB sería la forma más rápida de quedarse sin memoria.
    pub fn frame_raster(&self) -> kumbia_paint::Raster {
        kumbia_paint::Raster::new(self.spec.width, self.spec.height)
    }
}

/// Errores del motor.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("proyecto inválido: {0}")]
    InvalidProject(String),
    #[error("plantilla inválida: {0}")]
    InvalidTemplate(String),
    #[error("rango inválido: {from} → {to} ms")]
    InvalidRange { from: i64, to: i64 },
    #[error("no se encontró el audio: {0}")]
    AudioMissing(String),
    #[error("no se pudo cargar la piel de la plantilla: {0}")]
    Asset(String),
    #[error("FFmpeg no está disponible en el sistema")]
    FfmpegMissing,
    #[error("FFmpeg terminó con error: {0}")]
    FfmpegFailed(String),
    #[error("el render se canceló")]
    Cancelled,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumbia_core::{AudioRef, LyricDoc, Meta, PieceKind, TemplateRef};

    fn project() -> Project {
        Project {
            schema: kumbia_core::PROJECT_SCHEMA,
            kind: PieceKind::Lyric,
            audio: AudioRef {
                path: "song.mp3".into(),
                duration_ms: 245_000,
            },
            lyrics: LyricDoc::default(),
            meta: Meta::default(),
            template: TemplateRef {
                id: "LYRICS_H_DER".into(),
                params: Default::default(),
            },
            render: RenderSpec::default(),
            artwork: None,
            cutout: None,
        }
    }

    #[test]
    fn plan_de_un_tema_de_cuatro_minutos() {
        let plan = RenderPlan::from_project(&project()).unwrap();
        assert_eq!(plan.frame_count, 14_700);
        assert_eq!(plan.template_id, "LYRICS_H_DER");
    }

    #[test]
    fn el_tiempo_del_fotograma_avanza() {
        let plan = RenderPlan::from_project(&project()).unwrap();
        assert_eq!(plan.time_of(0), 0);
        assert_eq!(plan.time_of(60), 1_000);
        assert_eq!(plan.time_of(180), 3_000);
    }

    #[test]
    fn el_buffer_de_salida_tiene_el_tamano_pedido() {
        let plan = RenderPlan::from_project(&project()).unwrap();
        let raster = plan.frame_raster();
        assert_eq!(raster.width(), 1920);
        assert_eq!(raster.height(), 1080);
        assert_eq!(raster.data().len(), 1920 * 1080 * 4);
    }
}
