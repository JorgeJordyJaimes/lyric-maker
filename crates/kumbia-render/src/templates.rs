//! Catálogo de plantillas empaquetadas en el binario.
//!
//! Mantiene la lista única de plantillas horizontales (16:9) y verticales (9:16)
//! disponibles tanto en la app de escritorio como en las pruebas.

use kumbia_core::Template;
use serde::Serialize;

use crate::RenderError;

/// Plantilla de la rockola sin letra (R-B). No es una plantilla de canción:
/// solo se renderiza desde un proyecto rockola con su programación de
/// segmentos y épocas, por eso queda oculta en el selector de canciones.
pub const ROCKOLA_TEMPLATE_ID: &str = "ROCKOLA_ARTISTA";

/// Plantilla de rockola con foto a la izquierda y panel de perfil a la
/// derecha, calcada de la referencia visual del formato.
pub const ROCKOLA_PERFIL_TEMPLATE_ID: &str = "ROCKOLA_PERFIL";

/// Plantilla de rockola editorial: portada con vinilo, letra de la canción
/// activa, listado completo y pasarela de álbumes.
pub const ROCKOLA_EDITORIAL_TEMPLATE_ID: &str = "ROCKOLA_EDITORIAL";

/// Identificador anterior de la plantilla de rockola. Se acepta al cargar un
/// proyecto rockola viejo, pero no se usa en proyectos nuevos.
pub const LEGACY_ROCKOLA_TEMPLATE_ID: &str = "RB";

/// Resuelve el identificador de plantilla de un proyecto rockola, aceptando el
/// nombre anterior para no romper proyectos guardados.
pub fn rockola_template_id(id: &str) -> &str {
    if id == LEGACY_ROCKOLA_TEMPLATE_ID {
        ROCKOLA_TEMPLATE_ID
    } else {
        id
    }
}

struct TemplateEntry {
    id: &'static str,
    format: &'static str,
    counterpart: &'static str,
    manifest: &'static str,
}

const CATALOG: &[TemplateEntry] = &[
    // --- Gradiente cinematográfico ------------------------------------------
    TemplateEntry {
        id: "LYRICS_H_DER",
        format: "landscape",
        counterpart: "LYRICS_V",
        manifest: include_str!("../../../templates/LYRICS_H_DER/manifest.json"),
    },
    TemplateEntry {
        id: "LYRICS_H_IZQ",
        format: "landscape",
        counterpart: "LYRICS_V",
        manifest: include_str!("../../../templates/LYRICS_H_IZQ/manifest.json"),
    },
    TemplateEntry {
        id: "LYRICS_V",
        format: "vertical",
        counterpart: "LYRICS_H_DER",
        manifest: include_str!("../../../templates/LYRICS_V/manifest.json"),
    },
    // --- Editorial -----------------------------------------------------------
    TemplateEntry {
        id: "EDITORIAL_H",
        format: "landscape",
        counterpart: "EDITORIAL_V",
        manifest: include_str!("../../../templates/EDITORIAL_H/manifest.json"),
    },
    TemplateEntry {
        id: "EDITORIAL_V",
        format: "vertical",
        counterpart: "EDITORIAL_H",
        manifest: include_str!("../../../templates/EDITORIAL_V/manifest.json"),
    },
    // --- Discografía ---------------------------------------------------------
    TemplateEntry {
        id: "DISCOGRAFIA_H",
        format: "landscape",
        counterpart: "DISCOGRAFIA_V",
        manifest: include_str!("../../../templates/DISCOGRAFIA_H/manifest.json"),
    },
    TemplateEntry {
        id: "DISCOGRAFIA_V",
        format: "vertical",
        counterpart: "DISCOGRAFIA_H",
        manifest: include_str!("../../../templates/DISCOGRAFIA_V/manifest.json"),
    },
    TemplateEntry {
        id: "DISCOGRAFIA_RETRATO",
        format: "landscape",
        counterpart: "DISCOGRAFIA_RETRATO_V",
        manifest: include_str!("../../../templates/DISCOGRAFIA_RETRATO/manifest.json"),
    },
    TemplateEntry {
        id: "DISCOGRAFIA_RETRATO_V",
        format: "vertical",
        counterpart: "DISCOGRAFIA_RETRATO",
        manifest: include_str!("../../../templates/DISCOGRAFIA_RETRATO_V/manifest.json"),
    },
    // --- Rockola (fase 2): sin letra, solo desde un proyecto rockola --------
    TemplateEntry {
        id: ROCKOLA_TEMPLATE_ID,
        format: "landscape",
        counterpart: ROCKOLA_TEMPLATE_ID,
        manifest: include_str!("../../../templates/ROCKOLA_ARTISTA/manifest.json"),
    },
    TemplateEntry {
        id: ROCKOLA_PERFIL_TEMPLATE_ID,
        format: "landscape",
        counterpart: ROCKOLA_PERFIL_TEMPLATE_ID,
        manifest: include_str!("../../../templates/ROCKOLA_PERFIL/manifest.json"),
    },
    TemplateEntry {
        id: ROCKOLA_EDITORIAL_TEMPLATE_ID,
        format: "landscape",
        counterpart: ROCKOLA_EDITORIAL_TEMPLATE_ID,
        manifest: include_str!("../../../templates/ROCKOLA_EDITORIAL/manifest.json"),
    },
];

/// Descripción resumida de una plantilla para la interfaz.
#[derive(Debug, Clone, Serialize)]
pub struct TemplateOption {
    pub id: String,
    pub name: String,
    pub format: String,
    /// Familia declarada en `templates/familias/<id>.json`.
    pub family: String,
    pub has_ficha: bool,
    pub counterpart: String,
    /// Degradado de fondo generado a partir de la portada.
    pub gradient: bool,
    /// Familia Editorial: tres colores planos y disco.
    pub editorial: bool,
    /// La plantilla tiene región de portada.
    pub has_artwork: bool,
    /// La plantilla tiene región de firma/logo.
    pub has_wordmark: bool,
    /// La plantilla tiene región de disco/insignia.
    pub has_cover: bool,
    /// La plantilla tiene región de logotipo propio.
    pub has_logo: bool,
    /// La plantilla usa superficies glossy y la portada como fondo.
    pub glossy: bool,
    /// La plantilla muestra los controles de degradado para su panel propio.
    pub panel_gradient: bool,
    /// La plantilla permite elegir entre cubrir y contener la portada.
    pub has_artwork_fit: bool,
    /// Sigue embebida para proyectos viejos, pero no se ofrece en el selector.
    pub hidden: bool,
    /// Plantilla del formato Rockola (se elige en su propio selector).
    pub rockola: bool,
    /// Permite encuadre manual de la portada también en horizontal.
    pub framing: bool,
    /// Fuentes empaquetadas permitidas por esta familia. Vacío = catálogo completo.
    pub fonts: Vec<String>,
    pub default_font: Option<String>,
    pub default_ficha: Option<String>,
    pub default_highlight: Option<String>,
    pub default_backdrop_palette: Option<String>,
    pub default_editorial_palette: Option<String>,
    pub default_logo_scale: Option<f32>,
    pub default_logo_x: Option<f32>,
    pub default_logo_y: Option<f32>,
    pub default_lyric_size: Option<f32>,
    pub default_lyric_align: Option<String>,
    pub default_lyric_weight: Option<String>,
    pub default_lyric_line_height: Option<f32>,
    pub default_lyric_lines: Option<u32>,
    pub default_lyric_gap: Option<f32>,
    pub default_lyric_tracking: Option<f32>,
    pub default_lyric_color: Option<String>,
}

/// Resuelve la familia de una plantilla: la declarada en su manifiesto o,
/// si falta, la derivada de su modo de fondo (compatibilidad con lo previo
/// al contrato).
pub fn resolve_family(t: &Template) -> String {
    if !t.family.is_empty() {
        return t.family.clone();
    }
    match t.backdrop {
        kumbia_core::BackdropMode::Editorial => "editorial".into(),
        _ => "lyrics".into(),
    }
}

/// Lista todas las plantillas embebidas con sus metadatos de interfaz.
pub fn template_catalog() -> Vec<TemplateOption> {
    CATALOG
        .iter()
        .filter_map(|entry| {
            let t: Template = serde_json::from_str(entry.manifest).ok()?;
            let family = resolve_family(&t);
            Some(TemplateOption {
                id: t.id.clone(),
                name: t.name.clone(),
                format: entry.format.to_string(),
                family: family.clone(),
                has_ficha: t.region("ficha").is_some(),
                counterpart: entry.counterpart.to_string(),
                // Derivados de la familia declarada (única fuente): antes
                // venían del `backdrop`, y Discografía —familia propia con
                // backdrop editorial— heredaba el booleano por la otra vía.
                gradient: family == "lyrics",
                editorial: matches!(family.as_str(), "editorial" | "discografia"),
                has_artwork: t.region("artwork").is_some(),
                has_wordmark: t.region("wordmark").is_some(),
                has_cover: t.region("cover").is_some(),
                has_logo: t.region("logo").is_some() || t.region("wordmark").is_some(),
                glossy: t.glossy,
                panel_gradient: t.panel_gradient,
                has_artwork_fit: t.param_default("artwork_fit").is_some(),
                hidden: t.layout.is_rockola(),
                rockola: t.layout.is_rockola(),
                framing: t.framing,
                fonts: match t.params.get("font").map(|spec| &spec.kind) {
                    Some(kumbia_core::template::ParamKind::Choice { options }) => options.clone(),
                    _ => Vec::new(),
                },
                default_font: t
                    .param_default("font")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_ficha: t
                    .param_default("ficha")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_highlight: t
                    .param_default("highlight")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_backdrop_palette: t
                    .param_default("backdrop_palette")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_editorial_palette: t
                    .param_default("editorial_palette")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_logo_scale: t
                    .param_default("editorial_logo_scale")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_logo_x: t
                    .param_default("editorial_logo_x")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_logo_y: t
                    .param_default("editorial_logo_y")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_lyric_size: t
                    .param_default("lyric_size")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_lyric_align: t
                    .param_default("lyric_align")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_lyric_weight: t
                    .param_default("lyric_weight")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                default_lyric_line_height: t
                    .param_default("lyric_line_height")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_lyric_lines: t
                    .param_default("lyric_lines")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32),
                default_lyric_gap: t
                    .param_default("lyric_gap")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_lyric_tracking: t
                    .param_default("lyric_tracking")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                default_lyric_color: t
                    .param_default("lyric_color")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            })
        })
        .collect()
}

/// Opción de plantilla para el selector del formato Rockola.
#[derive(Debug, Clone, Serialize)]
pub struct RockolaTemplateOption {
    pub id: String,
    pub name: String,
}

/// Lista las plantillas disponibles para el formato Rockola, en el orden del
/// catálogo. Las incorporaciones futuras solo agregan su manifiesto y su
/// entrada en `CATALOG` con un layout de rockola.
pub fn rockola_template_catalog() -> Vec<RockolaTemplateOption> {
    CATALOG
        .iter()
        .filter_map(|entry| {
            let t: Template = serde_json::from_str(entry.manifest).ok()?;
            t.layout.is_rockola().then_some(RockolaTemplateOption {
                id: t.id,
                name: t.name,
            })
        })
        .collect()
}

/// Carga el manifiesto embebido de la plantilla indicada.
pub fn embedded_template(id: &str) -> Result<Template, RenderError> {
    let entry = CATALOG
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| RenderError::InvalidTemplate(format!("plantilla desconocida: {id}")))?;
    serde_json::from_str(entry.manifest)
        .map_err(|e| RenderError::InvalidTemplate(format!("{id}: {e}")))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::Skin;
    use kumbia_core::TemplateLayout;

    #[test]
    fn todas_las_plantillas_del_catalogo_son_validas_y_tienen_piel() {
        let catalog = template_catalog();
        assert_eq!(catalog.len(), 12);
        let hidden: Vec<&str> = catalog
            .iter()
            .filter(|item| item.hidden)
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(
            hidden,
            vec![
                ROCKOLA_TEMPLATE_ID,
                ROCKOLA_PERFIL_TEMPLATE_ID,
                ROCKOLA_EDITORIAL_TEMPLATE_ID
            ]
        );

        let mut ids = HashSet::new();
        for item in &catalog {
            assert!(ids.insert(item.id.clone()), "id duplicado: {}", item.id);
            let template = embedded_template(&item.id).expect("el manifiesto debe parsear");
            template.validate().expect("el manifiesto debe ser válido");

            // Verifica que cada plantilla tenga su contraparte en el otro formato.
            // La rockola es solo 16:9 y no tiene contraparte vertical.
            if !template.layout.is_rockola() {
                let pair = embedded_template(&item.counterpart).expect("debe existir contraparte");
                assert_ne!(
                    pair.format.width >= pair.format.height,
                    template.format.width >= template.format.height
                );
            }

            // Verifica que la piel carga y tiene board válido.
            let skin = Skin::embedded_for(&template.id);
            assert!(!skin.board_svg.is_empty());
        }

        let lyrics = catalog
            .iter()
            .find(|t| t.id == "LYRICS_H_DER")
            .expect("la familia Gradiente debe existir");
        assert!(lyrics.gradient);
        assert!(lyrics.framing);
        assert_eq!(lyrics.default_font.as_deref(), Some("sora"));
        assert_eq!(
            lyrics.fonts,
            vec!["sora", "manrope", "space_grotesk", "dmsans"]
        );

        let editorial = catalog
            .iter()
            .find(|t| t.id == "EDITORIAL_H")
            .expect("la familia Editorial debe existir");
        assert!(editorial.editorial);
        assert!(editorial.framing);
        assert_eq!(
            editorial.fonts,
            vec!["montserrat", "archivo_black", "sora", "league_spartan"]
        );
        assert_eq!(
            editorial.default_editorial_palette.as_deref(),
            Some("referencia")
        );

        let discografia = catalog
            .iter()
            .find(|t| t.id == "DISCOGRAFIA_H")
            .expect("la familia Discografía debe existir");
        assert!(discografia.editorial);
        assert!(discografia.glossy);
        assert!(discografia.framing);
        assert_eq!(discografia.family, "discografia");
        assert!(discografia.has_artwork);
        assert!(!discografia.has_cover);
        assert!(discografia.has_logo);
        assert_eq!(
            discografia.fonts,
            vec![
                "montserrat",
                "system:Helvetica Neue",
                "inter",
                "roboto",
                "source_sans_3",
                "manrope"
            ]
        );
        assert_eq!(
            discografia.default_editorial_palette.as_deref(),
            Some("variacion_5")
        );

        let retrato = catalog
            .iter()
            .find(|t| t.id == "DISCOGRAFIA_RETRATO")
            .expect("Retrato debe existir");
        assert_eq!(retrato.family, "discografia");
        assert!(retrato.glossy);
        assert!(retrato.editorial);
        assert!(retrato.panel_gradient);
        assert!(retrato.has_artwork_fit);
        assert!(retrato.has_artwork);
        assert!(retrato.has_ficha);
        assert!(retrato.has_logo);
        assert!(!retrato.has_cover);
        assert!(!retrato.has_wordmark);
        assert!(!retrato.framing, "Retrato no debe ofrecer zoom de portada");
        assert_eq!(retrato.default_font.as_deref(), Some("inter"));
        assert_eq!(retrato.default_lyric_lines, Some(3));
        assert_eq!(retrato.default_highlight.as_deref(), Some("full"));
        assert_eq!(
            retrato.default_editorial_palette.as_deref(),
            Some("variacion_5")
        );

        let retrato_v = catalog
            .iter()
            .find(|t| t.id == "DISCOGRAFIA_RETRATO_V")
            .expect("Retrato vertical debe existir");
        assert_eq!(retrato_v.format, "vertical");
        assert_eq!(retrato_v.family, "discografia");
        assert!(retrato_v.glossy);
        assert!(retrato_v.editorial);
        assert!(retrato_v.panel_gradient);
        assert!(retrato_v.has_artwork_fit);
        assert!(retrato_v.has_artwork);
        assert!(retrato_v.has_ficha);
        assert!(retrato_v.has_logo);
        assert!(!retrato_v.has_cover);
        assert!(!retrato_v.has_wordmark);
        assert!(
            !retrato_v.framing,
            "Retrato no debe ofrecer zoom de portada"
        );
        assert_eq!(retrato_v.counterpart, "DISCOGRAFIA_RETRATO");
        assert_eq!(retrato_v.default_lyric_lines, Some(3));

        // Solo Discografía Horizontal pide que la portada difuminada se vea
        // como textura de fondo; las demás conservan su fondo actual.
        for (id, expected) in [
            ("DISCOGRAFIA_H", true),
            ("DISCOGRAFIA_V", false),
            ("DISCOGRAFIA_RETRATO", false),
            ("DISCOGRAFIA_RETRATO_V", false),
            ("EDITORIAL_H", false),
            ("LYRICS_H_DER", false),
        ] {
            let template = embedded_template(id).expect("manifiesto válido");
            assert_eq!(
                template.ambient.is_some(),
                expected,
                "{id}: declaración de fondo ambiental inesperada"
            );
            template.validate().expect("el manifiesto debe validar");
        }

        let template = embedded_template("DISCOGRAFIA_RETRATO").expect("manifiesto válido");
        assert_eq!(template.layout, TemplateLayout::SplitPlayer);
        template.validate().expect("Retrato debe validar");
        let ficha = template.region("ficha").expect("falta ficha");
        let logo = template.region("logo").expect("falta logo");
        assert!(
            ficha.x + ficha.w <= logo.x,
            "el header no debe invadir el logo"
        );

        let vertical = embedded_template("DISCOGRAFIA_RETRATO_V").expect("manifiesto válido");
        assert_eq!(vertical.layout, TemplateLayout::SplitPlayer);
        vertical.validate().expect("Retrato vertical debe validar");
        let artwork = vertical.region("artwork").expect("falta artwork");
        let ficha = vertical.region("ficha").expect("falta ficha");
        let lyric = vertical.region("lyric").expect("falta lyric");
        let progress = vertical.region("progress").expect("falta progress");
        assert!(
            artwork.y + artwork.h <= ficha.y,
            "la portada invade la ficha"
        );
        assert!(ficha.y + ficha.h <= lyric.y, "la ficha invade la letra");
        assert!(
            lyric.y + lyric.h <= progress.y,
            "la letra invade el reproductor"
        );
        assert!(
            progress.y + progress.h <= 1.0 - vertical.safe_area.bottom,
            "el reproductor debe respetar la zona segura vertical"
        );

        // Capacidades de medios: el panel oculta lo que la plantilla no usa.
        assert!(lyrics.has_artwork);
        assert!(lyrics.has_wordmark);
        assert!(lyrics.has_logo);
        assert!(editorial.has_artwork);
        assert!(editorial.has_logo);
        assert!(editorial.has_cover);
        let editorial_v = catalog
            .iter()
            .find(|t| t.id == "EDITORIAL_V")
            .expect("EDITORIAL_V debe existir");
        assert!(!editorial_v.has_cover);
        assert!(editorial_v.has_logo);
        for item in catalog.iter().filter(|item| !item.rockola) {
            assert!(
                item.has_logo,
                "{}: toda plantilla de canción debe ofrecer la opción de logo",
                item.id
            );
        }

        // La vertical reserva bloques separados para letra, pista y progreso.
        let vertical: Template =
            serde_json::from_str(include_str!("../../../templates/EDITORIAL_V/manifest.json"))
                .expect("el manifiesto vertical debe ser válido");
        let lyric = vertical.region("lyric").expect("falta lyric");
        let track = vertical.region("track").expect("falta track");
        let progress = vertical.region("progress").expect("falta progress");
        let ficha = vertical.region("ficha").expect("falta ficha");
        let artwork = vertical.region("artwork").expect("falta artwork");
        assert!(artwork.y + artwork.h <= ficha.y, "la ficha invade la foto");
        assert!(ficha.y + ficha.h <= lyric.y, "la letra invade la ficha");
        assert!(lyric.y + lyric.h <= track.y, "la pista invade la letra");
        assert!(
            track.y + track.h <= progress.y,
            "el progreso invade la pista"
        );
    }

    #[test]
    fn toda_plantilla_declara_familia_resoluble() {
        for entry in CATALOG.iter() {
            let t: Template = serde_json::from_str(entry.manifest).expect("el manifiesto parsea");
            assert!(
                !t.family.is_empty(),
                "{}: el manifiesto debe declarar familia",
                t.id
            );
            assert_eq!(
                resolve_family(&t),
                t.family,
                "{}: la familia declarada no debe necesitar derivación",
                t.id
            );
            assert!(
                crate::families::family_by_id(&t.family).is_some(),
                "{}: la familia {} no tiene archivo",
                t.id,
                t.family
            );
        }
    }

    #[test]
    fn las_fuentes_de_plantilla_pertenecen_a_su_familia() {
        for entry in CATALOG.iter() {
            let t: Template = serde_json::from_str(entry.manifest).expect("el manifiesto parsea");
            let family = crate::families::family_by_id(&resolve_family(&t))
                .expect("la familia de la plantilla existe");
            if family.fonts.is_empty() {
                continue;
            }
            let options = match t.params.get("font").map(|spec| &spec.kind) {
                Some(kumbia_core::template::ParamKind::Choice { options }) => options.clone(),
                _ => continue,
            };
            for font in options {
                assert!(
                    family.fonts.contains(&font),
                    "{}: la fuente {} no pertenece a su familia",
                    t.id,
                    font
                );
            }
        }
    }

    #[test]
    fn la_plantilla_de_rockola_es_su_propia_y_acepta_el_nombre_viejo() {
        let template = embedded_template(ROCKOLA_TEMPLATE_ID).expect("plantilla de rockola");
        assert_eq!(template.layout, TemplateLayout::RockolaRb);
        assert_eq!(
            rockola_template_id(ROCKOLA_TEMPLATE_ID),
            ROCKOLA_TEMPLATE_ID
        );
        assert_eq!(
            rockola_template_id(LEGACY_ROCKOLA_TEMPLATE_ID),
            ROCKOLA_TEMPLATE_ID
        );
        let item = template_catalog()
            .into_iter()
            .find(|item| item.id == ROCKOLA_TEMPLATE_ID)
            .expect("la plantilla de rockola está en el catálogo");
        assert!(item.hidden, "no debe ofrecerse en el selector de canciones");
    }

    #[test]
    fn el_catalogo_de_rockola_lista_todas_sus_plantillas() {
        let templates = rockola_template_catalog();
        let ids: Vec<&str> = templates.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                ROCKOLA_TEMPLATE_ID,
                ROCKOLA_PERFIL_TEMPLATE_ID,
                ROCKOLA_EDITORIAL_TEMPLATE_ID
            ]
        );
        assert!(templates.iter().all(|t| !t.name.trim().is_empty()));

        let perfil = embedded_template(ROCKOLA_PERFIL_TEMPLATE_ID).expect("perfil");
        assert_eq!(perfil.layout, TemplateLayout::RockolaPerfil);
        let editorial = embedded_template(ROCKOLA_EDITORIAL_TEMPLATE_ID).expect("editorial");
        assert_eq!(editorial.layout, TemplateLayout::RockolaEditorial);
        assert_eq!(
            rockola_template_id("ROCKOLA_EDITORIAL"),
            ROCKOLA_EDITORIAL_TEMPLATE_ID
        );
        assert!(template_catalog()
            .iter()
            .filter(|item| item.rockola)
            .all(|item| item.hidden));
        assert!(template_catalog()
            .iter()
            .filter(|item| !item.rockola)
            .all(|item| !item.hidden && !item.id.starts_with("ROCKOLA_")));
        // La pasarela termina justo antes de que empiece el panel derecho.
        let carousel = editorial.region("carousel").expect("carousel");
        let index = editorial.region("index").expect("index");
        assert!(carousel.x + carousel.w <= index.x + 1e-4);
        assert!((carousel.x - editorial.region("album_cover").unwrap().x).abs() < 0.05);
    }

    #[test]
    fn una_familia_inventada_no_resuelve() {
        let mut t: Template =
            serde_json::from_str(CATALOG[0].manifest).expect("el manifiesto parsea");
        t.family = "inventada".into();
        assert_eq!(resolve_family(&t), "inventada");
        assert!(crate::families::family_by_id(&t.family).is_none());
    }
}
