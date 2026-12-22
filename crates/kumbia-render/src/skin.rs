//! Piel de una plantilla: capas y fuentes que viajan con el manifiesto.
//!
//! El motor no conoce nombres de archivo. La plantilla declara su `skin` y este
//! módulo lo carga; una plantilla nueva se agrega copiando su carpeta, sin tocar
//! el renderizador. Las rutas del manifiesto son relativas a su propia carpeta.
//!
//! El set de Gradiente queda embebido como respaldo para las plantillas sin
//! piel propia y para las pruebas.

use std::path::Path;

use kumbia_core::Template;
use kumbia_paint::Fonts;

use crate::RenderError;

const DEFAULT_BOARD: &str = include_str!("../../../templates/LYRICS_BASE/layers/board.svg");
const LYRICS_NOTE: &str = include_str!("../../../templates/LYRICS_BASE/layers/note.svg");
const LYRICS_DISPLAY_FONT: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-Bold.ttf");
const LYRICS_LYRIC_FONT: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-SemiBold.ttf");

const EDITORIAL_BOARD: &str = include_str!("../../../templates/EDITORIAL_BASE/layers/board.svg");
const EDITORIAL_DISPLAY_FONT: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Sniglet-ExtraBold.ttf");
const EDITORIAL_LYRIC_FONT: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-Medium.ttf");

/// Fondo de la rockola sin foto: azul grisáceo liso, como el fondo de la
/// referencia. La foto del cantante cubre este tablero en cuanto hay cue o
/// foto de segmento; nunca se ve un collage ni un marco chicha.
const ROCKOLA_BOARD: &str = include_str!("../../../templates/ROCKOLA_ARTISTA/layers/board.svg");

/// Fondo de la plantilla de perfil: azul con degradado suave y un panel
/// derecho apenas diferenciado, visible donde no llega la foto.
const ROCKOLA_PERFIL_BOARD: &str =
    include_str!("../../../templates/ROCKOLA_PERFIL/layers/board.svg");

/// Fondo editorial rosa pálido con la hoja clara, el panel derecho y la zona
/// de la pasarela.
const ROCKOLA_EDITORIAL_BOARD: &str =
    include_str!("../../../templates/ROCKOLA_EDITORIAL/layers/board.svg");

const DEFAULT_STICKER: &str =
    include_str!("../../../templates/LYRICS_BASE/layers/sticker-letra.svg");
const DEFAULT_NOTE: &str = include_str!("../../../templates/LYRICS_BASE/layers/note.svg");
const DEFAULT_WORDMARK: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/layers/wordmark.png");
const DEFAULT_DISPLAY_FONT: &[u8] = LYRICS_DISPLAY_FONT;
const DEFAULT_LYRIC_FONT: &[u8] = LYRICS_LYRIC_FONT;

/// Capas y fuentes ya cargadas, listas para el compositor.
#[derive(Debug, Clone)]
pub struct Skin {
    pub board_svg: String,
    pub wordmark_png: Option<Vec<u8>>,
    pub sticker_svg: Option<String>,
    pub note_svg: Option<String>,
    /// Fuente del rol display (wordmark, stickers).
    pub display_font: Vec<u8>,
    /// Fuente del rol letra.
    pub lyric_font: Vec<u8>,
}

impl Skin {
    /// Set por defecto: el de Gradiente, embebido en el binario.
    pub fn embedded() -> Self {
        Self {
            board_svg: DEFAULT_BOARD.to_string(),
            wordmark_png: Some(DEFAULT_WORDMARK.to_vec()),
            sticker_svg: Some(DEFAULT_STICKER.to_string()),
            note_svg: Some(DEFAULT_NOTE.to_string()),
            display_font: DEFAULT_DISPLAY_FONT.to_vec(),
            lyric_font: DEFAULT_LYRIC_FONT.to_vec(),
        }
    }

    /// Piel embebida correspondiente al identificador de plantilla (`T1`, `T3`, …).
    ///
    /// Permite que la app de escritorio empaquete todas las plantillas dentro
    /// del binario sin perder la pizarra propia de cada diseño.
    pub fn embedded_for(template_id: &str) -> Self {
        let rockola_board = match template_id {
            crate::templates::ROCKOLA_TEMPLATE_ID => Some(ROCKOLA_BOARD),
            crate::templates::ROCKOLA_PERFIL_TEMPLATE_ID => Some(ROCKOLA_PERFIL_BOARD),
            crate::templates::ROCKOLA_EDITORIAL_TEMPLATE_ID => Some(ROCKOLA_EDITORIAL_BOARD),
            _ => None,
        };
        if let Some(board) = rockola_board {
            // La referencia de la rockola es una interfaz limpia sobre la foto:
            // sin collage, sin marco y sin wordmark de esquina.
            let mut skin = Self::embedded();
            skin.board_svg = board.to_string();
            skin.wordmark_png = None;
            skin.note_svg = None;
            skin.sticker_svg = None;
            skin.display_font = LYRICS_DISPLAY_FONT.to_vec();
            skin.lyric_font = LYRICS_LYRIC_FONT.to_vec();
            return skin;
        }
        if matches!(
            template_id,
            "EDITORIAL_H"
                | "EDITORIAL_V"
                | "DISCOGRAFIA_H"
                | "DISCOGRAFIA_V"
                | "DISCOGRAFIA_RETRATO"
                | "DISCOGRAFIA_RETRATO_V"
        ) {
            let mut skin = Self::embedded();
            skin.board_svg = EDITORIAL_BOARD.to_string();
            skin.note_svg = None;
            skin.wordmark_png = None;
            skin.sticker_svg = None;
            skin.display_font = EDITORIAL_DISPLAY_FONT.to_vec();
            skin.lyric_font = EDITORIAL_LYRIC_FONT.to_vec();
            return skin;
        }
        let mut skin = Self::embedded();
        skin.board_svg = DEFAULT_BOARD.to_string();
        skin.note_svg = Some(LYRICS_NOTE.to_string());
        skin.display_font = LYRICS_DISPLAY_FONT.to_vec();
        skin.lyric_font = LYRICS_LYRIC_FONT.to_vec();
        skin
    }

    /// Carga la piel declarada por la plantilla.
    ///
    /// Si el manifiesto no declara ninguna capa, se usa [`Skin::embedded`]. Si
    /// declara una ruta y el archivo falta, es un error: una plantilla a medio
    /// empaquetar no debe renderizar en silencio con otra identidad.
    pub fn load(template: &Template, manifest_path: &Path) -> Result<Self, RenderError> {
        let mut skin = Self::embedded();
        let declared = &template.skin;

        let empty = declared.board.is_none()
            && declared.wordmark.is_none()
            && declared.sticker.is_none()
            && declared.note.is_none()
            && declared.fonts.is_empty();
        if empty {
            return Ok(skin);
        }

        let base = manifest_path.parent().unwrap_or_else(|| Path::new("."));

        if let Some(path) = &declared.board {
            skin.board_svg = read_text(base, path)?;
        }
        if let Some(path) = &declared.wordmark {
            skin.wordmark_png = Some(read_bytes(base, path)?);
        }
        if let Some(path) = &declared.sticker {
            skin.sticker_svg = Some(read_text(base, path)?);
        }
        if let Some(path) = &declared.note {
            skin.note_svg = Some(read_text(base, path)?);
        }
        if let Some(path) = declared.fonts.get("display") {
            skin.display_font = read_bytes(base, path)?;
        }
        if let Some(path) = declared.fonts.get("lyric") {
            skin.lyric_font = read_bytes(base, path)?;
        }

        Ok(skin)
    }

    /// Construye la colección de fuentes de esta piel.
    pub fn fonts(&self) -> Fonts {
        Fonts::from_data(&[&self.display_font, &self.lyric_font])
    }

    /// Construye la colección de fuentes añadiendo una tipografía elegida para la letra.
    pub fn fonts_for(&self, lyric: &crate::LyricFont) -> Fonts {
        self.fonts_for_roles(&[lyric])
    }

    /// Construye la colección con todos los roles tipográficos de la familia.
    ///
    /// La familia Cinematic usa cuatro roles (letra, título, metadatos e
    /// interfaz). Cargar solo la letra haría que el preview y el export
    /// cayeran a la fuente de la piel para los otros tres.
    pub fn fonts_for_roles(&self, roles: &[&crate::LyricFont]) -> Fonts {
        let mut data: Vec<&[u8]> = vec![&self.display_font, &self.lyric_font];
        let mut use_system = false;
        for role in roles {
            if let Some(extra) = role.extra_bytes {
                data.push(extra);
            }
            data.extend(role.faces.iter().copied());
            use_system |= role.use_system;
        }
        // Varios roles suelen compartir familia (Editorial usa la misma en
        // los cuatro): cada cara entra una sola vez, no una copia por rol.
        let mut seen = std::collections::HashSet::new();
        data.retain(|bytes| {
            let slice: &[u8] = bytes;
            seen.insert((slice.as_ptr() as usize, slice.len()))
        });
        if use_system {
            Fonts::from_data_with_system(&data)
        } else {
            Fonts::from_data(&data)
        }
    }
}

fn read_bytes(base: &Path, relative: &str) -> Result<Vec<u8>, RenderError> {
    let path = base.join(relative);
    std::fs::read(&path).map_err(|e| RenderError::Asset(format!("{}: {e}", path.display())))
}

fn read_text(base: &Path, relative: &str) -> Result<String, RenderError> {
    let path = base.join(relative);
    std::fs::read_to_string(&path)
        .map_err(|e| RenderError::Asset(format!("{}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn manifest_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../templates")
            .join(name)
            .join("manifest.json")
    }

    fn load(name: &str) -> Skin {
        let path = manifest_path(name);
        let raw = std::fs::read_to_string(&path).expect("el manifiesto debe existir");
        let template: Template = serde_json::from_str(&raw).expect("el manifiesto debe ser válido");
        Skin::load(&template, &path).expect("la piel debe cargar")
    }

    #[test]
    fn el_set_embebido_esta_completo() {
        let skin = Skin::embedded();
        assert!(!skin.board_svg.is_empty());
        assert!(skin.wordmark_png.as_ref().is_some_and(|p| !p.is_empty()));
        assert!(skin.sticker_svg.is_some());
        assert!(skin.note_svg.is_some());
        assert!(!skin.display_font.is_empty());
        assert!(!skin.lyric_font.is_empty());
    }

    #[test]
    fn carga_la_piel_declarada_por_gradiente() {
        let skin = load("LYRICS_H_DER");
        assert_eq!(skin.board_svg, DEFAULT_BOARD);
        let png = skin.wordmark_png.expect("Gradiente declara wordmark");
        assert_eq!(&png[..4], b"\x89PNG");
        assert!(skin.display_font.len() > 1000);
        assert!(skin.lyric_font.len() > 1000);
    }

    #[test]
    fn una_plantilla_sin_skin_usa_el_set_embebido() {
        // Una plantilla sin bloque `skin` hereda el set por defecto.
        let template: Template = serde_json::from_str(
            r#"{"schema":1,"id":"TX","name":"sin piel","version":"0","format":{"width":1920,"height":1080,"fps":[30]},"regions":{"lyric":{"x":0.0,"y":0.0,"w":1.0,"h":1.0}}}"#,
        )
        .expect("manifiesto mínimo válido");
        let skin = Skin::load(&template, Path::new(".")).expect("la piel debe cargar");
        assert_eq!(skin.board_svg, DEFAULT_BOARD);
        assert_eq!(
            skin.wordmark_png.as_deref(),
            Some(DEFAULT_WORDMARK),
            "sin piel propia se usa el set embebido"
        );
    }

    #[test]
    fn editorial_no_carga_nota_ni_wordmark() {
        let skin = Skin::embedded_for("EDITORIAL_H");
        assert!(skin.note_svg.is_none());
        assert!(skin.wordmark_png.is_none());
        assert!(skin.sticker_svg.is_none());
        assert!(!skin.lyric_font.is_empty());
    }

    #[test]
    fn el_perfil_de_rockola_tiene_su_tablero_y_no_carga_capas_chicha() {
        let skin = Skin::embedded_for(crate::ROCKOLA_PERFIL_TEMPLATE_ID);
        assert!(skin.board_svg.contains("rockola-bg"));
        assert_ne!(skin.board_svg, ROCKOLA_BOARD);
        assert!(skin.note_svg.is_none());
        assert!(skin.wordmark_png.is_none());
        assert!(skin.sticker_svg.is_none());
    }

    #[test]
    fn la_rockola_editorial_tiene_su_tablero_claro_sin_capas_chicha() {
        let skin = Skin::embedded_for(crate::ROCKOLA_EDITORIAL_TEMPLATE_ID);
        assert!(skin.board_svg.contains("editorial-bg"));
        assert_ne!(skin.board_svg, ROCKOLA_PERFIL_BOARD);
        assert!(skin.note_svg.is_none());
        assert!(skin.wordmark_png.is_none());
        assert!(skin.sticker_svg.is_none());
    }

    #[test]
    fn discografia_reutiliza_la_piel_editorial() {
        let skin = Skin::embedded_for("DISCOGRAFIA_H");
        assert!(skin.note_svg.is_none());
        assert!(skin.wordmark_png.is_none());
        assert!(skin.sticker_svg.is_none());
        assert!(!skin.lyric_font.is_empty());
    }

    #[test]
    fn la_piel_cinematic_carga_letra_titulo_metadatos_e_interfaz() {
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let lyric = crate::resolve_lyric_font(Some("sora"));
        let title = crate::resolve_lyric_font(Some("space_grotesk"));
        let meta = crate::resolve_lyric_font(Some("manrope"));
        let ui = crate::resolve_lyric_font(Some("dmsans"));
        let fonts = skin.fonts_for_roles(&[&lyric, &title, &meta, &ui]);
        for (family, weight) in [
            (lyric.family.as_str(), lyric.weight),
            (title.family.as_str(), title.weight),
            (meta.family.as_str(), meta.weight),
            (ui.family.as_str(), ui.weight),
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="120">
  <text x="10" y="90" font-family="{family}" font-weight="{weight}" font-size="64" fill="#FFFFFF">Kumbia</text>
</svg>"##
            );
            let raster = kumbia_paint::rasterize(&fonts, &svg).expect("debe rasterizar");
            assert!(
                raster.ink_bbox().is_some(),
                "{family} no se cargó en la piel cinematográfica"
            );
        }
    }
}
