//! Proyecto rockola (fase 2): un audio maestro ya pegado fuera de la app y
//! dos programaciones sobre su línea de tiempo.
//!
//! - **Segmentos de canción**: ficha, portada, foto de artista y letra con
//!   tiempos *locales* (cada tema empieza en 0). Al construir el plan se
//!   fusionan con offset en un solo [`LyricDoc`] absoluto; lo guardado nunca
//!   se reescribe (la presentación no contamina el archivo).
//! - **Cues de foto por época**: imagen del cantante y texto de etapa con su
//!   propio inicio/fin, independiente de los límites de las canciones.
//!
//! Diseño completo: `docs/superpowers/specs/2026-12-11-rockola-fase-2-design.md`.

use serde::{Deserialize, Serialize};

use crate::lyrics::{Cue, CueKind, LyricDoc};
use crate::project::{AudioRef, Meta, PieceKind, RenderSpec, TemplateRef};

/// Versión del esquema del archivo de proyecto rockola.
pub const ROCKOLA_SCHEMA: u32 = 1;

/// Techo de temas por rockola (RF-34): acota el índice y las cachés del render.
pub const ROCKOLA_MAX_SEGMENTS: usize = 15;

/// Una línea de letra dentro de un segmento, con tiempos locales.
/// `blank = true` separa estrofas y no lleva texto ni tiempo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RockolaLine {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<i64>,
    #[serde(default)]
    pub blank: bool,
}

/// Una canción del maestro: tramo del audio + sus datos de exhibición.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RockolaSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub meta: Meta,
    /// Portada del álbum del tema, ruta (relativa al proyecto o absoluta).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_path: Option<String>,
    /// Foto del cantante/grupo para este tema; si falta, manda el cue activo
    /// o la portada (cadena de fallback del render).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_photo_path: Option<String>,
    #[serde(default)]
    pub lyric_lines: Vec<RockolaLine>,
}

impl RockolaSegment {
    pub fn len_ms(&self) -> i64 {
        self.end_ms - self.start_ms
    }

    /// Tiene al menos un verso sincronizado (requisito de la plantilla con letra).
    pub fn has_synced_lyrics(&self) -> bool {
        self.lyric_lines
            .iter()
            .any(|line| !line.blank && line.start_ms.is_some())
    }
}

/// Una época del cantante: foto y texto («1974–1979») en un tramo del audio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub image_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// Proyecto rockola completo, tal como se guarda en disco.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RockolaProject {
    pub schema: u32,
    /// Siempre [`PieceKind::Rockola`]; se guarda para que el archivo se
    /// reconozca solo y un cargador equivocado lo rechace.
    pub kind: PieceKind,
    pub audio: AudioRef,
    pub template: TemplateRef,
    pub render: RenderSpec,
    pub segments: Vec<RockolaSegment>,
    #[serde(default)]
    pub photo_cues: Vec<PhotoCue>,
}

impl RockolaProject {
    /// Valida el proyecto completo. Los mensajes dicen qué está mal y dónde,
    /// porque el preflight tiene que señalarlos antes de un render de 45 min.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema > ROCKOLA_SCHEMA {
            return Err(format!(
                "el proyecto rockola usa el esquema {0} y esta versión solo entiende hasta {ROCKOLA_SCHEMA}",
                self.schema
            ));
        }
        if self.kind != PieceKind::Rockola {
            return Err("el archivo no es un proyecto rockola (kind distinto)".into());
        }
        if self.audio.duration_ms <= 0 {
            return Err("el audio maestro no tiene una duración válida".into());
        }
        if self.render.fps != 30 {
            return Err(format!(
                "la rockola exige 30 fps y el proyecto pide {}",
                self.render.fps
            ));
        }
        if self.segments.is_empty() {
            return Err("la rockola no tiene canciones".into());
        }
        if self.segments.len() > ROCKOLA_MAX_SEGMENTS {
            return Err(format!(
                "la rockola tiene {} temas y el techo es {ROCKOLA_MAX_SEGMENTS}",
                self.segments.len()
            ));
        }
        let mut prev_end: Option<i64> = None;
        for (i, seg) in self.segments.iter().enumerate() {
            let n = i + 1;
            if seg.start_ms < 0 || seg.end_ms > self.audio.duration_ms || seg.end_ms <= seg.start_ms
            {
                return Err(format!(
                    "el tema {n} va de {} a {} ms, fuera del audio maestro de {} ms",
                    seg.start_ms, seg.end_ms, self.audio.duration_ms
                ));
            }
            if let Some(prev) = prev_end {
                if seg.start_ms < prev {
                    return Err(format!(
                        "el tema {n} empieza en {} ms, antes de que termine el anterior ({prev} ms): hay solape",
                        seg.start_ms
                    ));
                }
            }
            prev_end = Some(seg.end_ms);
            let len = seg.len_ms();
            for line in &seg.lyric_lines {
                if line.blank {
                    continue;
                }
                if let Some(start) = line.start_ms {
                    if start < 0 || start >= len {
                        return Err(format!(
                            "el tema {n} tiene un verso en {start} ms, fuera de su tramo de {len} ms"
                        ));
                    }
                }
                if let Some(end) = line.end_ms {
                    if end <= 0 || end > len {
                        return Err(format!(
                            "el tema {n} tiene un verso que termina en {end} ms, fuera de su tramo de {len} ms"
                        ));
                    }
                }
            }
        }
        let mut prev_end: Option<i64> = None;
        for (i, cue) in self.photo_cues.iter().enumerate() {
            let n = i + 1;
            if cue.start_ms < 0 || cue.end_ms > self.audio.duration_ms || cue.end_ms <= cue.start_ms
            {
                return Err(format!(
                    "la foto de época {n} va de {} a {} ms, fuera del audio maestro de {} ms",
                    cue.start_ms, cue.end_ms, self.audio.duration_ms
                ));
            }
            if cue.image_path.trim().is_empty() {
                return Err(format!("la foto de época {n} no tiene imagen"));
            }
            if let Some(prev) = prev_end {
                if cue.start_ms < prev {
                    return Err(format!(
                        "la foto de época {n} empieza en {} ms, antes de que termine la anterior ({prev} ms): hay solape",
                        cue.start_ms
                    ));
                }
            }
            prev_end = Some(cue.end_ms);
        }
        Ok(())
    }

    /// Segmento que contiene `t`, si hay uno. En un hueco entre temas no hay
    /// segmento actual: la letra no suena y el progreso ya se completó.
    pub fn segment_at(&self, t_ms: i64) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| s.start_ms <= t_ms && t_ms < s.end_ms)
    }

    /// Segmento a exhibir en `t`: el que contiene el instante o, en un hueco,
    /// el último que empezó (su visual permanece hasta el tema siguiente).
    /// Antes del primer tema manda el primero.
    pub fn display_segment_at(&self, t_ms: i64) -> Option<usize> {
        if self.segments.is_empty() {
            return None;
        }
        match self.segment_at(t_ms) {
            Some(i) => Some(i),
            None => {
                let started = self
                    .segments
                    .iter()
                    .rposition(|s| s.start_ms <= t_ms)
                    .unwrap_or(0);
                Some(started)
            }
        }
    }

    /// Cue de foto activo en `t`: el que lo contiene o, en un hueco, el
    /// último que terminó. Antes del primer cue no hay ninguno (manda el
    /// fallback por segmento).
    pub fn photo_cue_at(&self, t_ms: i64) -> Option<usize> {
        self.photo_cues
            .iter()
            .position(|c| c.start_ms <= t_ms && t_ms < c.end_ms)
            .or_else(|| self.photo_cues.iter().rposition(|c| c.start_ms <= t_ms))
    }

    /// Fusiona la letra de todos los segmentos en un solo documento absoluto
    /// sumando el offset de cada segmento. Lo guardado (local) no se toca.
    pub fn merged_lyrics(&self) -> LyricDoc {
        let mut stanzas = Vec::new();
        for seg in &self.segments {
            let mut stanza = Vec::new();
            for line in &seg.lyric_lines {
                if line.blank {
                    if !stanza.is_empty() {
                        stanzas.push(std::mem::take(&mut stanza));
                    }
                    continue;
                }
                stanza.push(Cue {
                    text: line.text.clone(),
                    start_ms: line.start_ms.map(|s| seg.start_ms + s),
                    end_ms: line.end_ms.map(|e| seg.start_ms + e),
                    kind: CueKind::Lyric,
                });
            }
            if !stanza.is_empty() {
                stanzas.push(stanza);
            }
        }
        LyricDoc {
            stanzas,
            original: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{AudioRef, Meta, RenderSpec, TemplateRef};

    fn line(text: &str, start_ms: i64) -> RockolaLine {
        RockolaLine {
            text: text.into(),
            start_ms: Some(start_ms),
            end_ms: None,
            blank: false,
        }
    }

    fn project() -> RockolaProject {
        RockolaProject {
            schema: ROCKOLA_SCHEMA,
            kind: PieceKind::Rockola,
            audio: AudioRef {
                path: "maestro.mp3".into(),
                duration_ms: 600_000,
            },
            template: TemplateRef {
                id: "ROCKOLA_ARTISTA".into(),
                params: Default::default(),
            },
            render: RenderSpec::default(),
            segments: vec![
                RockolaSegment {
                    start_ms: 0,
                    end_ms: 240_000,
                    meta: Meta {
                        title: Some("Tema uno".into()),
                        artist: Some("Cantante".into()),
                        album: Some("Álbum A".into()),
                        year: Some(1975),
                        ..Meta::default()
                    },
                    artwork_path: Some("a.jpg".into()),
                    artist_photo_path: None,
                    lyric_lines: vec![line("verso uno", 2_000), line("verso dos", 5_000)],
                },
                RockolaSegment {
                    start_ms: 244_000,
                    end_ms: 600_000,
                    meta: Meta {
                        title: Some("Tema dos".into()),
                        ..Meta::default()
                    },
                    artwork_path: None,
                    artist_photo_path: None,
                    lyric_lines: vec![line("verso tres", 1_000)],
                },
            ],
            photo_cues: vec![
                PhotoCue {
                    start_ms: 0,
                    end_ms: 300_000,
                    image_path: "1974.jpg".into(),
                    caption: Some("1974–1979".into()),
                },
                PhotoCue {
                    start_ms: 360_000,
                    end_ms: 600_000,
                    image_path: "1980.jpg".into(),
                    caption: Some("1980–1985".into()),
                },
            ],
        }
    }

    #[test]
    fn proyecto_minimo_valida() {
        assert!(project().validate().is_ok());
    }

    #[test]
    fn la_fusion_suma_el_offset_y_respeta_stanzas() {
        let doc = project().merged_lyrics();
        assert_eq!(doc.stanzas.len(), 2);
        let first = &doc.stanzas[0][0];
        assert_eq!(first.start_ms, Some(2_000));
        let second = &doc.stanzas[1][0];
        assert_eq!(second.start_ms, Some(245_000));
        assert_eq!(second.text, "verso tres");
    }

    #[test]
    fn huecos_entre_temas_no_tienen_segmento_actual_pero_si_visual() {
        let p = project();
        // Hueco: 240_000..244_000 entre el tema 1 y el 2.
        assert_eq!(p.segment_at(242_000), None);
        assert_eq!(p.display_segment_at(242_000), Some(0));
        assert_eq!(p.segment_at(244_000), Some(1));
        assert_eq!(p.display_segment_at(0), Some(0));
    }

    #[test]
    fn cue_de_foto_en_hueco_manda_el_anterior() {
        let p = project();
        assert_eq!(p.photo_cue_at(100_000), Some(0));
        // Hueco 300_000..360_000: permanece la época anterior.
        assert_eq!(p.photo_cue_at(330_000), Some(0));
        assert_eq!(p.photo_cue_at(360_000), Some(1));
    }

    #[test]
    fn rechaza_solapes_fuera_de_rango_y_fps() {
        let mut p = project();
        p.segments[1].start_ms = 239_000;
        assert!(p.validate().unwrap_err().contains("solape"));

        let mut p = project();
        p.segments[0].lyric_lines[0].start_ms = Some(240_000);
        assert!(p.validate().unwrap_err().contains("fuera de su tramo"));

        let mut p = project();
        p.render.fps = 60;
        assert!(p.validate().unwrap_err().contains("30 fps"));

        let mut p = project();
        p.photo_cues[1].start_ms = 299_000;
        assert!(p.validate().unwrap_err().contains("solape"));

        let mut p = project();
        p.segments[0].end_ms = 700_000;
        assert!(p.validate().unwrap_err().contains("fuera del audio"));
    }

    #[test]
    fn serializa_y_relee() {
        let p = project();
        let json = serde_json::to_string(&p).unwrap();
        let back: RockolaProject = serde_json::from_str(&json).unwrap();
        assert_eq!(back, p);
    }
}
