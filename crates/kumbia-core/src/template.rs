//! Contrato de plantilla.
//!
//! Una plantilla es **un manifiesto y un set de capas**, no código. Declara
//! regiones en coordenadas normalizadas (0–1), de modo que 16:9 y 9:16 sean el
//! mismo motor con otro mapa.
//!
//! Dos reglas de diseño que este tipo hace cumplir:
//!
//! - **Parámetros cerrados.** Solo se puede tocar lo que el manifiesto declara.
//!   Lo demás es identidad y no se negocia por video.
//! - **Plantillas de solo lectura.** Viajan compiladas en el binario: el
//!   colaborador no puede romper la identidad del canal sin recompilar.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::TEMPLATE_SCHEMA;

/// Rectángulo en coordenadas normalizadas. `(0,0)` es la esquina superior
/// izquierda; `(1,1)` la inferior derecha.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Region {
    /// Comprueba que la región esté dentro del cuadro y tenga área positiva.
    pub fn is_valid(&self) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && self.x >= 0.0
            && self.y >= 0.0
            && self.x + self.w <= 1.0001
            && self.y + self.h <= 1.0001
    }

    /// Convierte la región a píxeles para un tamaño de cuadro dado.
    pub fn to_pixels(&self, width: u32, height: u32) -> (f32, f32, f32, f32) {
        let w = self.w * width as f32;
        let h = self.h * height as f32;
        (self.x * width as f32, self.y * height as f32, w, h)
    }
}

/// Margen que ninguna interfaz externa debe tapar (barras de YouTube, overscan
/// de televisores, botones de Shorts).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SafeArea {
    #[serde(default)]
    pub top: f32,
    #[serde(default)]
    pub right: f32,
    #[serde(default)]
    pub bottom: f32,
    #[serde(default)]
    pub left: f32,
}

impl Default for SafeArea {
    fn default() -> Self {
        Self {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }
    }
}

impl SafeArea {
    /// Zona segura de un televisor: el 6 % inferior puede quedar recortado.
    pub fn tv() -> Self {
        Self {
            bottom: 0.06,
            ..Self::default()
        }
    }

    /// Zona segura de YouTube Shorts.
    pub fn shorts() -> Self {
        Self {
            bottom: 0.15,
            right: 0.10,
            ..Self::default()
        }
    }
}

/// Resolución y tasas admitidas por la plantilla.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    /// Tasas de fotogramas soportadas, en orden de preferencia.
    pub fps: Vec<u32>,
}

/// Tipo de valor de un parámetro expuesto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ParamKind {
    Bool,
    /// Conjunto cerrado de opciones.
    Choice {
        options: Vec<String>,
    },
    /// Número dentro de un rango.
    Number {
        min: f32,
        max: f32,
    },
}

/// Un parámetro que el usuario puede cambiar sin romper la identidad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    pub kind: ParamKind,
    pub default: serde_json::Value,
    /// Etiqueta visible en la UI.
    pub label: String,
}

/// Assets que una plantilla empaqueta y que el render debe cargar.
///
/// Las rutas son **relativas a la carpeta del manifiesto**. Una plantilla sin
/// `skin` usa el set embebido del motor, que es el de T1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinSpec {
    #[serde(default)]
    pub board: Option<String>,
    #[serde(default)]
    pub wordmark: Option<String>,
    #[serde(default)]
    pub sticker: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// Rol tipográfico → archivo de fuente.
    #[serde(default)]
    pub fonts: BTreeMap<String, String>,
}

/// Modo de fondo del lienzo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMode {
    /// Fondo sólido definido únicamente por la pizarra de la piel.
    #[default]
    Solid,
    /// Usa la portada ampliada, desenfocada y oscurecida debajo del marco SVG.
    AmbientArtwork,
    /// Degradado generado a partir de la portada o de una paleta manual.
    Gradient,
    /// Grandes superficies planas con panel de foto y bloque de color.
    Editorial,
}

/// Estilo de encuadre de la portada.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkStyle {
    /// Borde crema clásico alrededor de la portada.
    #[default]
    Framed,
    /// A sangre: llena su región sin marco crema.
    Bleed,
    /// Tarjeta polaroid crema con pie amplio y cinta adhesiva chicha.
    Polaroid,
    /// Foto a sangre con bordes fundidos en el fondo.
    Cinematic,
}

/// Estilo de la ficha documental.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FichaStyle {
    #[default]
    Chicha,
    /// Metadatos compactos en blanco/gris, estilo editorial.
    Cinematic,
    /// Fila horizontal de metadatos, estilo navegación editorial.
    Editorial,
}

/// Estilo de la barra de progreso.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStyle {
    #[default]
    Chicha,
    /// Línea fina y tiempos discretos.
    Cinematic,
    /// Línea con acento, glifo de reproducción y tiempos.
    Editorial,
}

/// Portada difuminada como fondo ambiental de la familia glossy.
///
/// Sin este ajuste, el desenfoque del reproductor es tan fuerte que la portada
/// se reduce a un color plano. Con él, la imagen ampliada se reconoce como
/// textura y aporta sus propios colores al lienzo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AmbientBackdrop {
    /// Intensidad del desenfoque, como fracción del alto del lienzo (0.02–0.2).
    pub blur: f32,
    /// Oscuridad máxima del velo que protege la lectura del texto (0–0.9).
    pub shade: f32,
}

/// Alineación horizontal de texto en la ficha.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

fn default_true() -> bool {
    true
}

/// Composición general de la plantilla.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateLayout {
    /// Composición clásica: portada y ficha sobre el fondo de la familia.
    #[default]
    Classic,
    /// Dos paneles: portada a sangre y reproductor editorial a la derecha.
    SplitPlayer,
    /// Rockola sin letra (R-B): foto del artista a sangre, nombre y época
    /// sobrepuestos, índice de canciones, mosaico de álbumes y reproductor
    /// inferior. Los datos vienen de la programación por segmentos/cues del
    /// proyecto rockola, no de un proyecto de canción.
    RockolaRb,
    /// Rockola sin letra con foto a la izquierda y panel de perfil a la
    /// derecha: pestañas, canciones populares, mosaico de álbumes y
    /// reproductor inferior. También vive de la programación por segmentos y
    /// cues de un proyecto rockola.
    RockolaPerfil,
    /// Rockola editorial: portada con vinilo a la izquierda, letra de la
    /// canción activa en el centro, listado completo a la derecha y pasarela
    /// de portadas abajo a la izquierda. Vive de la programación por
    /// segmentos de un proyecto rockola.
    RockolaEditorial,
}

impl TemplateLayout {
    /// Las plantillas de rockola no son plantillas de canción: no tienen letra
    /// ni se ofrecen en el selector de canciones.
    pub fn is_rockola(self) -> bool {
        matches!(
            self,
            Self::RockolaRb | Self::RockolaPerfil | Self::RockolaEditorial
        )
    }
}

/// Manifiesto completo de una plantilla.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    /// Familia declarada en `templates/familias/<id>.json`. Vacía = se deriva
    /// por `backdrop` (compatibilidad con manifiestos externos).
    #[serde(default)]
    pub family: String,
    pub format: Format,
    /// Regiones por nombre: `artwork`, `lyric`, `index`, `runway`, `progress`,
    /// `ficha`, `wordmark`, `title`.
    pub regions: BTreeMap<String, Region>,
    #[serde(default)]
    pub params: BTreeMap<String, ParamSpec>,
    #[serde(default)]
    pub safe_area: SafeArea,
    /// Capas que forman la piel de esta plantilla.
    #[serde(default)]
    pub skin: SkinSpec,
    /// Tratamiento del fondo respecto a la portada.
    #[serde(default)]
    pub backdrop: BackdropMode,
    /// Cómo se enmarca la portada dentro de su región.
    #[serde(default)]
    pub artwork_style: ArtworkStyle,
    /// Estilo de la ficha documental.
    #[serde(default)]
    pub ficha_style: FichaStyle,
    /// Estilo de la barra de progreso.
    #[serde(default)]
    pub progress_style: ProgressStyle,
    /// Si la portada permite encuadre manual también en horizontal.
    #[serde(default)]
    pub framing: bool,
    /// Alineación horizontal de las filas de la ficha.
    #[serde(default)]
    pub ficha_align: TextAlign,
    /// Si se dibuja la etiqueta `LETRA` encima de la región de letra.
    #[serde(default = "default_true")]
    pub sticker: bool,
    /// Si la plantilla usa la nota instrumental en los silencios.
    #[serde(default = "default_true")]
    pub note: bool,
    /// Superficies oscuras y brillantes, con la portada difuminada de fondo.
    #[serde(default)]
    pub glossy: bool,
    /// La portada difuminada se reconoce como textura de fondo. Requiere `glossy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<AmbientBackdrop>,
    /// Composición general de la plantilla.
    #[serde(default)]
    pub layout: TemplateLayout,
    /// La plantilla usa el degradado de fondo configurable también en su
    /// panel propio (Retrato), aunque su `backdrop` sea editorial.
    #[serde(default)]
    pub panel_gradient: bool,
    /// La posición del logo se fijó a mano: se saltan solape y zona segura.
    #[serde(skip)]
    pub manual_wordmark: bool,
}

/// Regiones de contenido que la marca de esquina no puede tapar.
///
/// El logo es un adorno; la ficha, la letra, el título y la barra son el dato.
/// «Cada dato aparece una sola vez por cuadro» también significa que ningún
/// dato puede quedar debajo del logo.
const WORDMARK_EXCLUSIONS: &[&str] = &["ficha", "lyric", "title", "track", "progress"];

/// Indica si dos rectángulos comparten área (tocarse por el borde no cuenta).
fn overlaps(a: &Region, b: &Region) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

impl Template {
    /// Devuelve una región por nombre.
    pub fn region(&self, name: &str) -> Option<&Region> {
        self.regions.get(name)
    }

    /// Comprueba coherencia básica del manifiesto.
    pub fn validate(&self) -> Result<(), TemplateError> {
        if self.schema > TEMPLATE_SCHEMA {
            return Err(TemplateError::SchemaTooNew);
        }
        if self.id.trim().is_empty() {
            return Err(TemplateError::MissingId);
        }
        if self.format.width == 0 || self.format.height == 0 || self.format.fps.is_empty() {
            return Err(TemplateError::InvalidFormat);
        }
        // Las tasas declaradas deben ser honestas: el resto del motor acota a
        // 1..=240 y un manifiesto que prometa más está mintiendo sobre lo que
        // soporta.
        if !self.format.fps.iter().all(|f| (1..=240).contains(f)) {
            return Err(TemplateError::InvalidFormat);
        }
        for (name, region) in &self.regions {
            if !region.is_valid() {
                return Err(TemplateError::InvalidRegion(name.clone()));
            }
        }
        // Las plantillas de rockola no tienen región de letra: su contenido
        // es la programación de segmentos/cues, no versos.
        if !self.layout.is_rockola() && self.region("lyric").is_none() {
            return Err(TemplateError::MissingRegion("lyric".into()));
        }

        // La marca de esquina no puede tapar datos ni la barra. Esta regla es
        // para los manifiestos; el ajuste manual del usuario es una decisión
        // explícita y se salta el chequeo.
        if !self.manual_wordmark {
            if let Some(mark) = self.region("wordmark") {
                for name in WORDMARK_EXCLUSIONS {
                    if let Some(region) = self.region(name) {
                        if overlaps(mark, region) {
                            return Err(TemplateError::RegionOverlap(
                                "wordmark".into(),
                                (*name).into(),
                            ));
                        }
                    }
                }
                // Y debe caber entera en la zona que ninguna interfaz del
                // reproductor tapa (botones de Shorts, overscan de TV).
                let safe = &self.safe_area;
                let eps = 1e-4;
                if mark.x < safe.left - eps
                    || mark.y < safe.top - eps
                    || mark.x + mark.w > 1.0 - safe.right + eps
                    || mark.y + mark.h > 1.0 - safe.bottom + eps
                {
                    return Err(TemplateError::UnsafeRegion("wordmark".into()));
                }
            }
        }
        // El fondo ambiental solo existe dentro del reproductor glossy, y sus
        // rangos evitan dos fracasos opuestos: un desenfoque que no se nota o
        // uno que aplana la portada en un color único.
        if let Some(ambient) = &self.ambient {
            if !self.glossy {
                return Err(TemplateError::InvalidAmbient("requiere glossy"));
            }
            if !(0.02..=0.2).contains(&ambient.blur) {
                return Err(TemplateError::InvalidAmbient("blur fuera de 0.02–0.2"));
            }
            if !(0.0..=0.9).contains(&ambient.shade) {
                return Err(TemplateError::InvalidAmbient("shade fuera de 0–0.9"));
            }
        }
        // Los parámetros declarados deben ser honestos: un default fuera de
        // las opciones (o del rango) caía en silencio a fallbacks del motor.
        // Conjunto cerrado vacío = sin declarar (la puerta de la app inyecta
        // sus opciones); eso no se valida aquí.
        for (name, spec) in &self.params {
            match &spec.kind {
                ParamKind::Choice { options } if !options.is_empty() => {
                    if let Some(default) = spec.default.as_str() {
                        if !options.iter().any(|option| option == default) {
                            return Err(TemplateError::InvalidParam(name.clone()));
                        }
                    }
                }
                ParamKind::Number { min, max } => {
                    if let Some(value) = spec.default.as_f64() {
                        if (value as f32) < *min || (value as f32) > *max {
                            return Err(TemplateError::InvalidParam(name.clone()));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Valor por defecto de un parámetro, o `None` si no está declarado.
    pub fn param_default(&self, name: &str) -> Option<&serde_json::Value> {
        self.params.get(name).map(|spec| &spec.default)
    }
}

/// Errores de validación de plantilla.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TemplateError {
    #[error("la plantilla usa un esquema más nuevo que el soportado")]
    SchemaTooNew,
    #[error("la plantilla no declara identificador")]
    MissingId,
    #[error("la plantilla declara un formato inválido")]
    InvalidFormat,
    #[error("la región «{0}» se sale del cuadro o no tiene área")]
    InvalidRegion(String),
    #[error("falta la región obligatoria «{0}»")]
    MissingRegion(String),
    #[error("las regiones «{0}» y «{1}» se solapan: la marca no puede tapar datos")]
    RegionOverlap(String, String),
    #[error("la región «{0}» invade la zona segura declarada por la propia plantilla")]
    UnsafeRegion(String),
    #[error("el fondo ambiental es inválido: {0}")]
    InvalidAmbient(&'static str),
    #[error("el parámetro «{0}» declara un valor por defecto fuera de lo permitido")]
    InvalidParam(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> Template {
        let mut regions = BTreeMap::new();
        regions.insert(
            "lyric".to_string(),
            Region {
                x: 0.42,
                y: 0.18,
                w: 0.50,
                h: 0.44,
            },
        );
        regions.insert(
            "artwork".to_string(),
            Region {
                x: 0.06,
                y: 0.16,
                w: 0.30,
                h: 0.53,
            },
        );
        Template {
            schema: TEMPLATE_SCHEMA,
            id: "T1".into(),
            name: "Reproductor 16:9".into(),
            version: "0.1.0".into(),
            family: String::new(),
            format: Format {
                width: 1920,
                height: 1080,
                fps: vec![30, 60],
            },
            regions,
            params: BTreeMap::new(),
            safe_area: SafeArea::tv(),
            skin: SkinSpec::default(),
            backdrop: BackdropMode::Solid,
            artwork_style: ArtworkStyle::Framed,
            ficha_style: FichaStyle::Chicha,
            progress_style: ProgressStyle::Chicha,
            framing: false,
            ficha_align: TextAlign::Left,
            sticker: true,
            note: true,
            glossy: false,
            ambient: None,
            layout: TemplateLayout::Classic,
            panel_gradient: false,
            manual_wordmark: false,
        }
    }

    #[test]
    fn layout_ausente_cae_en_classic() {
        let mut value = serde_json::to_value(manifest()).unwrap();
        value.as_object_mut().unwrap().remove("layout");
        let parsed: Template = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.layout, TemplateLayout::Classic);
    }

    #[test]
    fn layout_split_player_se_lee() {
        let mut value = serde_json::to_value(manifest()).unwrap();
        value["layout"] = json!("split_player");
        let parsed: Template = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.layout, TemplateLayout::SplitPlayer);
    }

    #[test]
    fn layout_rockola_perfil_se_lee_y_no_exige_letra() {
        let mut value = serde_json::to_value(manifest()).unwrap();
        value["layout"] = json!("rockola_perfil");
        value["regions"].as_object_mut().unwrap().remove("lyric");
        let parsed: Template = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.layout, TemplateLayout::RockolaPerfil);
        assert!(parsed.layout.is_rockola());
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn layout_rockola_editorial_se_lee_y_no_exige_letra_generica() {
        let mut value = serde_json::to_value(manifest()).unwrap();
        value["layout"] = json!("rockola_editorial");
        value["regions"].as_object_mut().unwrap().remove("lyric");
        let parsed: Template = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.layout, TemplateLayout::RockolaEditorial);
        assert!(parsed.layout.is_rockola());
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn manifiesto_valido_pasa() {
        assert!(manifest().validate().is_ok());
    }

    #[test]
    fn un_default_fuera_de_las_opciones_no_valida() {
        let mut template = manifest();
        template.params.insert(
            "palette".into(),
            ParamSpec {
                kind: ParamKind::Choice {
                    options: vec!["chicha".into(), "cine".into()],
                },
                default: json!("neon-que-no-existe"),
                label: "Paleta".into(),
            },
        );
        assert!(matches!(
            template.validate(),
            Err(TemplateError::InvalidParam(name)) if name == "palette"
        ));
    }

    #[test]
    fn un_default_numerico_fuera_de_rango_no_valida() {
        let mut template = manifest();
        template.params.insert(
            "lyric_size".into(),
            ParamSpec {
                kind: ParamKind::Number { min: 0.6, max: 1.6 },
                default: json!(9.9),
                label: "Tamaño".into(),
            },
        );
        assert!(matches!(
            template.validate(),
            Err(TemplateError::InvalidParam(name)) if name == "lyric_size"
        ));
    }

    #[test]
    fn opciones_vacias_no_se_validan_contra_el_default() {
        // La puerta de la app inyecta sus opciones sobre estos params; un
        // conjunto vacío declara «sin conjunto cerrado», no «todo inválido».
        let mut template = manifest();
        template.params.insert(
            "meta_overrides".into(),
            ParamSpec {
                kind: ParamKind::Choice {
                    options: Vec::new(),
                },
                default: json!({}),
                label: "Ajustes".into(),
            },
        );
        assert!(template.validate().is_ok());
    }

    #[test]
    fn el_fondo_ambiental_se_declara_en_el_manifiesto() {
        let mut value = serde_json::to_value(manifest()).expect("serializa");
        value["glossy"] = json!(true);
        value["ambient"] = json!({ "blur": 0.07, "shade": 0.68 });
        let parsed: Template = serde_json::from_value(value).expect("el manifiesto debe parsear");
        let ambient = parsed.ambient.expect("declara fondo ambiental");
        assert!((ambient.blur - 0.07).abs() < 1e-6);
        assert!((ambient.shade - 0.68).abs() < 1e-6);
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn sin_fondo_ambiental_el_campo_ausente_no_inventa_nada() {
        let value = serde_json::to_value(manifest()).expect("serializa");
        assert!(value.get("ambient").is_none());
        let parsed: Template = serde_json::from_value(value).expect("el manifiesto debe parsear");
        assert_eq!(parsed.ambient, None);
    }

    #[test]
    fn el_fondo_ambiental_fuera_de_rango_no_valida() {
        fn rechaza(glossy: bool, blur: f32, shade: f32, motivo: &'static str) {
            let mut t = manifest();
            t.glossy = glossy;
            t.ambient = Some(AmbientBackdrop { blur, shade });
            assert_eq!(
                t.validate(),
                Err(TemplateError::InvalidAmbient(motivo)),
                "glossy {glossy} / blur {blur} / shade {shade} debe rechazarse"
            );
        }
        rechaza(true, 0.0, 0.6, "blur fuera de 0.02–0.2");
        rechaza(true, 0.5, 0.6, "blur fuera de 0.02–0.2");
        rechaza(true, 0.07, 1.0, "shade fuera de 0–0.9");
        rechaza(true, 0.07, -0.1, "shade fuera de 0–0.9");
        rechaza(false, 0.07, 0.6, "requiere glossy");
    }

    #[test]
    fn sin_region_de_letra_falla() {
        let mut t = manifest();
        t.regions.remove("lyric");
        assert_eq!(
            t.validate(),
            Err(TemplateError::MissingRegion("lyric".into()))
        );
    }

    #[test]
    fn region_fuera_de_cuadro_falla() {
        let mut t = manifest();
        t.regions.insert(
            "wordmark".into(),
            Region {
                x: 0.9,
                y: 0.0,
                w: 0.2,
                h: 0.1,
            },
        );
        assert_eq!(
            t.validate(),
            Err(TemplateError::InvalidRegion("wordmark".into()))
        );
    }

    #[test]
    fn el_logo_no_puede_tapar_la_ficha() {
        // La ficha ocupa la parte superior y el logo cae encima de su primera
        // fila: un dato tapado, aunque el manifiesto «parezca» razonable.
        let mut t = manifest();
        t.regions.insert(
            "ficha".into(),
            Region {
                x: 0.12,
                y: 0.09,
                w: 0.76,
                h: 0.16,
            },
        );
        t.regions.insert(
            "wordmark".into(),
            Region {
                x: 0.81,
                y: 0.04,
                w: 0.14,
                h: 0.11,
            },
        );
        assert_eq!(
            t.validate(),
            Err(TemplateError::RegionOverlap(
                "wordmark".into(),
                "ficha".into()
            ))
        );
    }

    #[test]
    fn tocarse_por_el_borde_no_es_solape() {
        let mut t = manifest();
        t.regions.insert(
            "ficha".into(),
            Region {
                x: 0.19,
                y: 0.09,
                w: 0.62,
                h: 0.16,
            },
        );
        t.regions.insert(
            "wordmark".into(),
            Region {
                x: 0.81,
                y: 0.04,
                w: 0.14,
                h: 0.11,
            },
        );
        assert!(t.validate().is_ok());
    }

    #[test]
    fn el_logo_no_puede_vivir_en_la_zona_insegura() {
        // Zona segura de Shorts: 10 % a la derecha. Un logo que la invada queda
        // debajo de los botones del reproductor.
        let mut t = manifest();
        t.format.width = 1080;
        t.format.height = 1920;
        t.safe_area = SafeArea::shorts();
        t.regions.insert(
            "wordmark".into(),
            Region {
                x: 0.87,
                y: 0.045,
                w: 0.092,
                h: 0.06,
            },
        );
        assert_eq!(
            t.validate(),
            Err(TemplateError::UnsafeRegion("wordmark".into()))
        );
    }

    #[test]
    fn un_fps_declarado_imposible_falla() {
        let mut t = manifest();
        t.format.fps = vec![30, 4_000_000_000];
        assert_eq!(t.validate(), Err(TemplateError::InvalidFormat));
    }

    #[test]
    fn region_a_pixeles() {
        let r = Region {
            x: 0.5,
            y: 0.5,
            w: 0.25,
            h: 0.25,
        };
        let (x, y, w, h) = r.to_pixels(1920, 1080);
        assert_eq!((x, y, w, h), (960.0, 540.0, 480.0, 270.0));
    }

    #[test]
    fn parametro_por_defecto() {
        let mut t = manifest();
        t.params.insert(
            "background".into(),
            ParamSpec {
                kind: ParamKind::Choice {
                    options: vec!["static".into(), "drift".into()],
                },
                default: json!("drift"),
                label: "Fondo".into(),
            },
        );
        assert_eq!(t.param_default("background"), Some(&json!("drift")));
        assert_eq!(t.param_default("nope"), None);
    }
}
