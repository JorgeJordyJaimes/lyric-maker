//! Catálogo de tipografías empaquetadas y soporte para fuentes del sistema.
//!
//! Cada fuente recomendada viaja embebida en el binario para mantener
//! determinismo entre máquinas. El usuario también puede elegir una familia
//! instalada en Windows mediante el prefijo `system:`; la ventana limita esa
//! opción a la familia chicha.

use kumbia_paint::Fonts;
use serde::Serialize;

const LILITA_ONE: &[u8] = include_bytes!("../../../assets/fonts/LilitaOne-Regular.ttf");
const SHRIKHAND: &[u8] = include_bytes!("../../../assets/fonts/Shrikhand-Regular.ttf");
const CHICLE: &[u8] = include_bytes!("../../../assets/fonts/Chicle-Regular.ttf");
const TITAN_ONE: &[u8] = include_bytes!("../../../assets/fonts/TitanOne-Regular.ttf");
const LUCKIEST_GUY: &[u8] = include_bytes!("../../../assets/fonts/LuckiestGuy-Regular.ttf");
const BANGERS: &[u8] = include_bytes!("../../../assets/fonts/Bangers-Regular.ttf");
const KNEWAVE: &[u8] = include_bytes!("../../../assets/fonts/Knewave-Regular.ttf");
const PERMANENT_MARKER: &[u8] = include_bytes!("../../../assets/fonts/PermanentMarker-Regular.ttf");
const PAYTONE_ONE: &[u8] = include_bytes!("../../../assets/fonts/PaytoneOne-Regular.ttf");
const RIGHTEOUS: &[u8] = include_bytes!("../../../assets/fonts/Righteous-Regular.ttf");
const ARCHIVO_BLACK: &[u8] = include_bytes!("../../../assets/fonts/ArchivoBlack-Regular.ttf");
const ANTON: &[u8] = include_bytes!("../../../assets/fonts/Anton-Regular.ttf");
const BUNGEE: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Bungee-Regular.ttf");
const SNIGLET: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Sniglet-ExtraBold.ttf");

const MONTSERRAT_REGULAR: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-Regular.ttf");
const MONTSERRAT_MEDIUM: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-Medium.ttf");
const MONTSERRAT_SEMIBOLD: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-SemiBold.ttf");
const MONTSERRAT_BOLD: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-Bold.ttf");
const MONTSERRAT_EXTRABOLD: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-ExtraBold.ttf");
const MONTSERRAT_BLACK: &[u8] =
    include_bytes!("../../../templates/EDITORIAL_BASE/fonts/Montserrat-Black.ttf");
const MONTSERRAT_FACES: &[&[u8]] = &[
    MONTSERRAT_REGULAR,
    MONTSERRAT_MEDIUM,
    MONTSERRAT_SEMIBOLD,
    MONTSERRAT_BOLD,
    MONTSERRAT_EXTRABOLD,
    MONTSERRAT_BLACK,
];

const SORA_REGULAR: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-Regular.ttf");
const SORA_MEDIUM: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-Medium.ttf");
const SORA_SEMIBOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-SemiBold.ttf");
const SORA_BOLD: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-Bold.ttf");
const SORA_EXTRABOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Sora-ExtraBold.ttf");
const SORA_FACES: &[&[u8]] = &[
    SORA_REGULAR,
    SORA_MEDIUM,
    SORA_SEMIBOLD,
    SORA_BOLD,
    SORA_EXTRABOLD,
];

const SPACE_GROTESK_REGULAR: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-Regular.ttf");
const SPACE_GROTESK_MEDIUM: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-Medium.ttf");
const SPACE_GROTESK_SEMIBOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-SemiBold.ttf");
const SPACE_GROTESK_BOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-Bold.ttf");
const SPACE_GROTESK_FACES: &[&[u8]] = &[
    SPACE_GROTESK_REGULAR,
    SPACE_GROTESK_MEDIUM,
    SPACE_GROTESK_SEMIBOLD,
    SPACE_GROTESK_BOLD,
];

const MANROPE_REGULAR: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Manrope-Regular.ttf");
const MANROPE_MEDIUM: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Manrope-Medium.ttf");
const MANROPE_SEMIBOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Manrope-SemiBold.ttf");
const MANROPE_BOLD: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Manrope-Bold.ttf");
const MANROPE_EXTRABOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/Manrope-ExtraBold.ttf");
const MANROPE_FACES: &[&[u8]] = &[
    MANROPE_REGULAR,
    MANROPE_MEDIUM,
    MANROPE_SEMIBOLD,
    MANROPE_BOLD,
    MANROPE_EXTRABOLD,
];

const DM_SANS_REGULAR: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-Regular.ttf");
const DM_SANS_MEDIUM: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-Medium.ttf");
const DM_SANS_SEMIBOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-SemiBold.ttf");
const DM_SANS_BOLD: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-Bold.ttf");
const DM_SANS_EXTRABOLD: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-ExtraBold.ttf");
const DM_SANS_BLACK: &[u8] =
    include_bytes!("../../../templates/LYRICS_BASE/fonts/DMSans-Black.ttf");
const DM_SANS_FACES: &[&[u8]] = &[
    DM_SANS_REGULAR,
    DM_SANS_MEDIUM,
    DM_SANS_SEMIBOLD,
    DM_SANS_BOLD,
    DM_SANS_EXTRABOLD,
    DM_SANS_BLACK,
];

const LEAGUE_SPARTAN_REGULAR: &[u8] =
    include_bytes!("../../../assets/fonts/LeagueSpartan-Regular.ttf");
const LEAGUE_SPARTAN_MEDIUM: &[u8] =
    include_bytes!("../../../assets/fonts/LeagueSpartan-Medium.ttf");
const LEAGUE_SPARTAN_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/fonts/LeagueSpartan-SemiBold.ttf");
const LEAGUE_SPARTAN_BOLD: &[u8] = include_bytes!("../../../assets/fonts/LeagueSpartan-Bold.ttf");
const LEAGUE_SPARTAN_EXTRABOLD: &[u8] =
    include_bytes!("../../../assets/fonts/LeagueSpartan-ExtraBold.ttf");
const LEAGUE_SPARTAN_BLACK: &[u8] = include_bytes!("../../../assets/fonts/LeagueSpartan-Black.ttf");
const LEAGUE_SPARTAN_FACES: &[&[u8]] = &[
    LEAGUE_SPARTAN_REGULAR,
    LEAGUE_SPARTAN_MEDIUM,
    LEAGUE_SPARTAN_SEMIBOLD,
    LEAGUE_SPARTAN_BOLD,
    LEAGUE_SPARTAN_EXTRABOLD,
    LEAGUE_SPARTAN_BLACK,
];

const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-Bold.ttf");
const INTER_EXTRABOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-ExtraBold.ttf");
const INTER_BLACK: &[u8] = include_bytes!("../../../assets/fonts/Inter-Black.ttf");
const INTER_FACES: &[&[u8]] = &[
    INTER_REGULAR,
    INTER_MEDIUM,
    INTER_SEMIBOLD,
    INTER_BOLD,
    INTER_EXTRABOLD,
    INTER_BLACK,
];

const ROBOTO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Roboto-Regular.ttf");
const ROBOTO_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Roboto-Medium.ttf");
const ROBOTO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Roboto-Bold.ttf");
const ROBOTO_BLACK: &[u8] = include_bytes!("../../../assets/fonts/Roboto-Black.ttf");
const ROBOTO_FACES: &[&[u8]] = &[ROBOTO_REGULAR, ROBOTO_MEDIUM, ROBOTO_BOLD, ROBOTO_BLACK];

const SOURCE_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/SourceSans3-Regular.ttf");
const SOURCE_SANS_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/SourceSans3-Medium.ttf");
const SOURCE_SANS_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/fonts/SourceSans3-Semibold.ttf");
const SOURCE_SANS_BOLD: &[u8] = include_bytes!("../../../assets/fonts/SourceSans3-Bold.ttf");
const SOURCE_SANS_BLACK: &[u8] = include_bytes!("../../../assets/fonts/SourceSans3-Black.ttf");
const SOURCE_SANS_FACES: &[&[u8]] = &[
    SOURCE_SANS_REGULAR,
    SOURCE_SANS_MEDIUM,
    SOURCE_SANS_SEMIBOLD,
    SOURCE_SANS_BOLD,
    SOURCE_SANS_BLACK,
];

/// Fuente recomendada empaquetada con el motor.
pub struct FontPreset {
    pub id: &'static str,
    pub label: &'static str,
    /// Cara base: define familia y peso intrínseco cuando no se pide otro.
    pub data: &'static [u8],
    /// Caras adicionales para familias con pesos reales. Vacío = una sola cara.
    pub faces: &'static [&'static [u8]],
    /// Familias que pueden ofrecer esta fuente. Vacío = todas.
    pub families: &'static [&'static str],
}

/// Colección de fuentes recomendadas. Cada preset declara en qué familias se
/// ofrece; una lista vacía la deja disponible para todas.
pub const LYRIC_FONTS: &[FontPreset] = &[
    FontPreset {
        id: "montserrat",
        label: "Montserrat — geométrica editorial",
        data: MONTSERRAT_MEDIUM,
        faces: MONTSERRAT_FACES,
        families: &[],
    },
    FontPreset {
        id: "lilita_one",
        label: "Lilita One — cartel con fuerza",
        data: LILITA_ONE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "shrikhand",
        label: "Shrikhand — chicha retro",
        data: SHRIKHAND,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "chicle",
        label: "Chicle — condensada latina",
        data: CHICLE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "titan_one",
        label: "Titan One — cartel grueso",
        data: TITAN_ONE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "luckiest_guy",
        label: "Luckiest Guy — afiche callejero",
        data: LUCKIEST_GUY,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "bangers",
        label: "Bangers — rótulo expresivo",
        data: BANGERS,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "knewave",
        label: "Knewave — pincel rotulado",
        data: KNEWAVE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "permanent_marker",
        label: "Permanent Marker — marcador",
        data: PERMANENT_MARKER,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "paytone_one",
        label: "Paytone One — redonda firme",
        data: PAYTONE_ONE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "righteous",
        label: "Righteous — geométrica retro",
        data: RIGHTEOUS,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "archivo_black",
        label: "Archivo Black — display sólida",
        data: ARCHIVO_BLACK,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "league_spartan",
        label: "League Spartan — geométrica compacta",
        data: LEAGUE_SPARTAN_REGULAR,
        faces: LEAGUE_SPARTAN_FACES,
        families: &[],
    },
    FontPreset {
        id: "anton",
        label: "Anton — condensada alta",
        data: ANTON,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "bungee",
        label: "Bungee — display cuadrada",
        data: BUNGEE,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "sniglet",
        label: "Sniglet — redonda original",
        data: SNIGLET,
        faces: &[],
        families: &[],
    },
    FontPreset {
        id: "sora",
        label: "Sora — geométrica cinematográfica",
        data: SORA_SEMIBOLD,
        faces: SORA_FACES,
        families: &[],
    },
    FontPreset {
        id: "space_grotesk",
        label: "Space Grotesk — display moderna",
        data: SPACE_GROTESK_BOLD,
        faces: SPACE_GROTESK_FACES,
        families: &[],
    },
    FontPreset {
        id: "manrope",
        label: "Manrope — metadatos legibles",
        data: MANROPE_MEDIUM,
        faces: MANROPE_FACES,
        families: &[],
    },
    FontPreset {
        id: "inter",
        label: "Inter — sans contemporánea",
        data: INTER_REGULAR,
        faces: INTER_FACES,
        families: &["discografia"],
    },
    FontPreset {
        id: "roboto",
        label: "Roboto — geométrica neutra",
        data: ROBOTO_REGULAR,
        faces: ROBOTO_FACES,
        families: &["discografia"],
    },
    FontPreset {
        id: "source_sans_3",
        label: "Source Sans 3 — humanista",
        data: SOURCE_SANS_REGULAR,
        faces: SOURCE_SANS_FACES,
        families: &["discografia"],
    },
    FontPreset {
        id: "dmsans",
        label: "DM Sans — interfaz y detalle",
        data: DM_SANS_MEDIUM,
        faces: DM_SANS_FACES,
        families: &[],
    },
];

/// Configuración tipográfica resuelta para las líneas de letra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricFont {
    pub family: String,
    pub weight: u16,
    pub extra_bytes: Option<&'static [u8]>,
    /// Caras adicionales de la misma familia (para pesos reales).
    pub faces: &'static [&'static [u8]],
    /// Pesos disponibles, si la familia trae varias caras.
    pub weights: Vec<u16>,
    pub use_system: bool,
}

impl Default for LyricFont {
    fn default() -> Self {
        Self {
            family: "Sniglet".into(),
            weight: 800,
            extra_bytes: None,
            faces: &[],
            weights: vec![800],
            use_system: false,
        }
    }
}

/// Opción serializable para el selector de la interfaz.
#[derive(Debug, Clone, Serialize)]
pub struct FontOption {
    pub id: String,
    pub label: String,
    /// Peso intrínseco de la cara base; para `normal`.
    pub base_weight: u16,
    /// Pesos reales disponibles, ordenados de menor a mayor.
    pub weights: Vec<u16>,
    /// Familias que pueden mostrar esta fuente. Vacío = todas.
    pub families: Vec<String>,
}

/// Catálogo completo de fuentes disponibles para la interfaz.
#[derive(Debug, Clone, Serialize)]
pub struct FontCatalog {
    pub bundled: Vec<FontOption>,
    pub system: Vec<String>,
}

/// Resuelve un identificador (`"lilita_one"`, `"system:Impact"`, etc.) a su fuente real.
///
/// Cacheado por identificador: inspeccionar caras (`fontdb`) es lo caro del
/// rebuild de preview y el resultado es el mismo para el mismo id. La caché
/// es de proceso y los `LyricFont` son referencias a bytes estáticos.
pub fn resolve_lyric_font(spec: Option<&str>) -> LyricFont {
    let Some(raw) = spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return LyricFont::default();
    };
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, LyricFont>>,
    > = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(hit) = map.get(raw) {
            return hit.clone();
        }
    }
    let resolved = resolve_lyric_font_uncached(Some(raw));
    if let Ok(mut map) = cache.lock() {
        map.insert(raw.to_string(), resolved.clone());
    }
    resolved
}

fn resolve_lyric_font_uncached(spec: Option<&str>) -> LyricFont {
    let Some(raw) = spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return LyricFont::default();
    };

    if let Some(family) = raw.strip_prefix("system:") {
        let family = family.trim();
        if !family.is_empty() {
            // Helvetica Neue no viaja con Windows. Si la máquina no la tiene,
            // Inter conserva el aire grotesco en vez de caer en una serif.
            if family.eq_ignore_ascii_case("Helvetica Neue") && !Fonts::system_has_family(family) {
                return resolve_lyric_font(Some("inter"));
            }
            return LyricFont {
                family: family.to_string(),
                weight: 700,
                extra_bytes: None,
                faces: &[],
                weights: Vec::new(),
                use_system: true,
            };
        }
    }

    if let Some(preset) = LYRIC_FONTS.iter().find(|p| p.id == raw) {
        if let Some((family, weight)) = Fonts::inspect_font(preset.data) {
            // Una familia con caras reales no necesita el refuerzo faux: el
            // motor elige la cara por `font-weight`. Las de una sola cara
            // llevan su único archivo y conservan el refuerzo.
            let multi = !preset.faces.is_empty();
            let weights = if multi {
                preset
                    .faces
                    .iter()
                    .filter_map(|data| Fonts::inspect_font(data).map(|(_, weight)| weight))
                    .collect()
            } else {
                vec![weight]
            };
            return LyricFont {
                family,
                weight,
                extra_bytes: if multi { None } else { Some(preset.data) },
                faces: preset.faces,
                weights,
                use_system: false,
            };
        }
    }

    LyricFont::default()
}

/// Devuelve todas las fuentes recomendadas empaquetadas y las instaladas en el sistema.
pub fn font_catalog() -> FontCatalog {
    let bundled = LYRIC_FONTS
        .iter()
        .map(|p| {
            let resolved = resolve_lyric_font(Some(p.id));
            let mut weights = resolved.weights.clone();
            weights.sort_unstable();
            weights.dedup();
            FontOption {
                id: p.id.to_string(),
                label: p.label.to_string(),
                base_weight: resolved.weight,
                weights,
                families: p.families.iter().map(|name| name.to_string()).collect(),
            }
        })
        .collect();
    let system = Fonts::system_families();
    FontCatalog { bundled, system }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumbia_paint::{font_family, rasterize};

    #[test]
    fn todas_las_fuentes_empaquetadas_se_inspeccionan_y_rasterizan() {
        for preset in LYRIC_FONTS {
            let resolved = resolve_lyric_font(Some(preset.id));
            assert!(
                !resolved.use_system,
                "{} no debería requerir sistema",
                preset.id
            );
            let fonts = Fonts::from_data(&[preset.data]);
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200">
  <text x="20" y="140" font-family="{}" font-weight="{}" font-size="90" fill="#F4EFE2">Kumbia ñá¡!</text>
</svg>"##,
                font_family(&resolved.family),
                resolved.weight
            );
            let raster = rasterize(&fonts, &svg).expect("debe rasterizar");
            assert!(
                raster.ink_bbox().is_some(),
                "la fuente {} ({}) no produjo tinta",
                preset.id,
                resolved.family
            );
        }
    }

    #[test]
    fn resuelve_fuente_del_sistema() {
        let f = resolve_lyric_font(Some("system:Arial"));
        assert!(f.use_system);
        assert_eq!(f.family, "Arial");
    }

    #[test]
    fn helvetica_neue_cae_en_inter_cuando_no_esta_instalada() {
        let f = resolve_lyric_font(Some("system:Helvetica Neue"));
        if Fonts::system_has_family("Helvetica Neue") {
            assert_eq!(f.family, "Helvetica Neue");
            assert!(f.use_system);
        } else {
            assert_eq!(f.family, "Inter");
            assert!(!f.use_system);
        }
    }

    #[test]
    fn montserrat_tiene_los_seis_pesos_y_se_rasterizan_distintos() {
        let resolved = resolve_lyric_font(Some("montserrat"));
        assert_eq!(resolved.family, "Montserrat");
        assert_eq!(resolved.faces.len(), 6);
        for weight in [400, 500, 600, 700, 800, 900] {
            assert!(resolved.weights.contains(&weight), "falta el peso {weight}");
        }

        let fonts = Fonts::from_data(resolved.faces);
        let extent = |weight: u16| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="400">
  <text x="20" y="300" font-family="{}" font-weight="{weight}" font-size="200" fill="#FFFFFF">ATRÉVETE</text>
</svg>"##,
                font_family(&resolved.family)
            );
            let raster = rasterize(&fonts, &svg).expect("debe rasterizar");
            let (_, _, width, _) = raster.ink_bbox().expect("debe tener tinta");
            width
        };
        assert!(
            extent(900) > extent(500),
            "Black debe ser más ancho que Medium"
        );
    }

    #[test]
    fn editorial_ofrece_sus_cuatro_familias_y_los_pesos_reales() {
        for (id, family, weights) in [
            (
                "montserrat",
                "Montserrat",
                &[400, 500, 600, 700, 800, 900][..],
            ),
            ("archivo_black", "Archivo Black", &[400][..]),
            ("sora", "Sora", &[400, 500, 600, 700, 800][..]),
            (
                "league_spartan",
                "League Spartan",
                &[400, 500, 600, 700, 800, 900][..],
            ),
        ] {
            let resolved = resolve_lyric_font(Some(id));
            assert_eq!(resolved.family, family);
            for weight in weights {
                assert!(
                    resolved.weights.contains(weight),
                    "{id} no declara el peso {weight}"
                );
            }
        }
    }

    #[test]
    fn todas_las_caras_empaquetadas_rasterizan() {
        for preset in LYRIC_FONTS {
            for face in preset.faces {
                let (family, weight) = Fonts::inspect_font(face).expect("cara válida");
                let fonts = Fonts::from_data(&[face]);
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200">
  <text x="20" y="140" font-family="{}" font-weight="{weight}" font-size="90" fill="#F4EFE2">Kumbia ñá¡!</text>
</svg>"##,
                    font_family(&family)
                );
                let raster = rasterize(&fonts, &svg).expect("debe rasterizar");
                assert!(
                    raster.ink_bbox().is_some(),
                    "la cara {family} {weight} de {} no produjo tinta",
                    preset.id
                );
            }
        }
    }

    #[test]
    fn el_catalogo_expone_los_pesos_reales_de_cada_familia() {
        let catalog = font_catalog();
        for (id, weights) in [
            ("montserrat", &[400, 500, 600, 700, 800, 900][..]),
            ("archivo_black", &[400][..]),
            ("sora", &[400, 500, 600, 700, 800][..]),
            ("league_spartan", &[400, 500, 600, 700, 800, 900][..]),
            ("manrope", &[400, 500, 600, 700, 800][..]),
            ("space_grotesk", &[400, 500, 600, 700][..]),
            ("dmsans", &[400, 500, 600, 700, 800, 900][..]),
        ] {
            let option = catalog
                .bundled
                .iter()
                .find(|font| font.id == id)
                .unwrap_or_else(|| panic!("falta {id} en el catálogo"));
            assert_eq!(option.weights, weights, "pesos inesperados para {id}");
        }
    }

    #[test]
    fn las_fuentes_nuevas_quedan_scopeadas_a_discografia() {
        let catalog = font_catalog();
        for id in ["inter", "roboto", "source_sans_3"] {
            let option = catalog
                .bundled
                .iter()
                .find(|font| font.id == id)
                .unwrap_or_else(|| panic!("falta {id} en el catálogo"));
            assert_eq!(option.families, vec!["discografia"]);
        }
        let manrope = catalog
            .bundled
            .iter()
            .find(|font| font.id == "manrope")
            .expect("falta manrope");
        assert!(
            manrope.families.is_empty(),
            "Manrope ya existía para todas las familias"
        );
    }

    #[test]
    fn cinematic_tiene_las_caras_y_los_pesos_de_su_jerarquia() {
        for (id, family, weights) in [
            ("sora", "Sora", &[400, 500, 600, 700, 800][..]),
            ("space_grotesk", "Space Grotesk", &[400, 500, 600, 700][..]),
            ("manrope", "Manrope", &[400, 500, 600, 700, 800][..]),
            ("dmsans", "DM Sans", &[400, 500, 600, 700, 800, 900][..]),
        ] {
            let resolved = resolve_lyric_font(Some(id));
            assert_eq!(resolved.family, family);
            assert_eq!(resolved.faces.len(), weights.len());
            for weight in weights {
                assert!(
                    resolved.weights.contains(weight),
                    "{id} no declara el peso {weight}"
                );
            }
        }
    }

    #[test]
    fn sora_bold_es_mas_ancha_que_semibold() {
        let resolved = resolve_lyric_font(Some("sora"));
        let fonts = Fonts::from_data(resolved.faces);
        let extent = |weight: u16| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="400">
  <text x="20" y="300" font-family="{}" font-weight="{weight}" font-size="200" fill="#FFFFFF">ATRÉVETE</text>
</svg>"##,
                font_family(&resolved.family)
            );
            let raster = rasterize(&fonts, &svg).expect("debe rasterizar");
            let (_, _, width, _) = raster.ink_bbox().expect("debe tener tinta");
            width
        };
        assert!(
            extent(700) > extent(600),
            "Bold debe ser más ancha que SemiBold"
        );
    }
}
