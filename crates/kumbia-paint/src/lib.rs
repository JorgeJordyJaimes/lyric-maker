//! Rasterizado y composición.
//!
//! Dos responsabilidades, separadas a propósito:
//!
//! 1. **Rasterizar una vez** las capas que no cambian: pizarra, collage,
//!    stickers, wordmark, y cada línea de letra con su tratamiento completo
//!    (degradado, contorno, rotación). Se hace fuera del bucle de fotogramas y
//!    se cachea.
//! 2. **Componer por fotograma**: rellenar el fondo y estampar capas ya
//!    rasterizadas con su desplazamiento y su opacidad.
//!
//! Este crate **no conoce el proyecto ni la letra**: recibe SVG ya armados y
//! rectángulos ya resueltos. Así se puede probar el dibujo con fotogramas
//! dorados sin montar un proyecto entero.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use resvg::tiny_skia::{Color, FilterQuality, Paint, Pixmap, PixmapPaint, Rect, Transform};
use resvg::usvg;
use resvg::usvg::fontdb;
use thiserror::Error;

/// Caché de fuentes del sistema para no re-escanear Windows en cada cambio de fuente.
fn cached_system_db() -> &'static fontdb::Database {
    static SYSTEM_DB: OnceLock<fontdb::Database> = OnceLock::new();
    SYSTEM_DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// Colección de fuentes con la que se rasteriza texto.
///
/// Se construye **una vez** por proceso: cargar las fuentes del sistema cuesta
/// cientos de milisegundos la primera vez y nada después.
pub struct Fonts {
    db: Arc<fontdb::Database>,
}

/// Fuente display, empaquetada para que el render no dependa del sistema.
const BUNGEE: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Bungee-Regular.ttf");
/// Fuente de la letra, redonda y de peso alto.
const SNIGLET: &[u8] = include_bytes!("../../../templates/LYRICS_BASE/fonts/Sniglet-ExtraBold.ttf");

impl Fonts {
    /// Carga las fuentes del sistema.
    ///
    /// Solo para spikes y herramientas de diagnóstico. El producto usa
    /// [`Fonts::bundled`]: la misma tipografía en todas las máquinas es
    /// condición del determinismo.
    pub fn system() -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Self { db: Arc::new(db) }
    }

    /// Carga las fuentes que viajan con el binario.
    ///
    /// No toca el sistema de archivos ni el registro de fuentes del sistema:
    /// el look es el mismo en cualquier máquina, incluso si el usuario no tiene
    /// instalada la familia.
    pub fn bundled() -> Self {
        Self::from_data(&[BUNGEE, SNIGLET])
    }

    /// Carga un conjunto de fuentes desde bytes.
    ///
    /// Lo usa la piel de cada plantilla: las fuentes viajan con el paquete y
    /// nunca se resuelven contra el sistema.
    pub fn from_data(fonts: &[&[u8]]) -> Self {
        let mut db = fontdb::Database::new();
        for data in fonts {
            if !data.is_empty() {
                db.load_font_data(data.to_vec());
            }
        }
        Self { db: Arc::new(db) }
    }

    /// Combina fuentes empaquetadas con las fuentes instaladas en el sistema.
    ///
    /// Las empaquetadas se cargan encima para que `Bungee` y `Sniglet` sigan
    /// disponibles para stickers, ficha y relojes aunque se elija una fuente de Windows.
    pub fn from_data_with_system(fonts: &[&[u8]]) -> Self {
        let mut db = cached_system_db().clone();
        for data in fonts {
            if !data.is_empty() {
                db.load_font_data(data.to_vec());
            }
        }
        Self { db: Arc::new(db) }
    }

    /// Indica si una familia está instalada en el sistema, sin distinguir
    /// mayúsculas. Se usa para no caer en una fuente de relleno cuando una
    /// opción del selector no existe en esta máquina.
    pub fn system_has_family(family: &str) -> bool {
        cached_system_db().faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(family.trim()))
        })
    }

    /// Lista ordenada y sin duplicados de las familias tipográficas instaladas en el sistema.
    pub fn system_families() -> Vec<String> {
        let mut names = BTreeSet::new();
        for face in cached_system_db().faces() {
            if let Some((family, _)) = face.families.first() {
                let trimmed = family.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('@') {
                    names.insert(trimmed.to_string());
                }
            }
        }
        names.into_iter().collect()
    }

    /// Lee el nombre de familia principal y el peso de un archivo TTF/OTF en memoria.
    pub fn inspect_font(data: &[u8]) -> Option<(String, u16)> {
        if data.is_empty() {
            return None;
        }
        let mut db = fontdb::Database::new();
        db.load_font_data(data.to_vec());
        let face = db.faces().next()?;
        let family = face.families.first()?.0.clone();
        Some((family, face.weight.0))
    }

    /// Carga solo las fuentes indicadas. Es lo que usará el producto.
    pub fn from_files(paths: &[std::path::PathBuf]) -> Result<Self, PaintError> {
        let mut db = fontdb::Database::new();
        for path in paths {
            db.load_font_file(path)
                .map_err(|e| PaintError::Font(format!("{}: {e}", path.display())))?;
        }
        Ok(Self { db: Arc::new(db) })
    }

    fn options(&self) -> usvg::Options<'_> {
        usvg::Options {
            fontdb: Arc::clone(&self.db),
            ..usvg::Options::default()
        }
    }
}

/// Familia tipográfica lista para un atributo `font-family="..."`.
///
/// usvg interpreta la lista de familias y un nombre que termina en dígito
/// —como «Source Sans 3»— se corta en «Source Sans». Entrecomillar el nombre
/// mantiene la familia completa y no altera las que ya funcionaban.
pub fn font_family(family: &str) -> String {
    let escaped = family
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!("'{escaped}'")
}

/// Búfer RGBA de 8 bits por canal, fila a fila, sin padding.
///
/// Envuelve un `Pixmap` de tiny-skia para no copiar 8 MB por fotograma.
#[derive(Clone)]
pub struct Raster {
    pub pixmap: Pixmap,
}

impl std::fmt::Debug for Raster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Raster")
            .field("width", &self.pixmap.width())
            .field("height", &self.pixmap.height())
            .finish()
    }
}

/// Multiplica el color por el alfa antes de entregar la imagen a tiny-skia.
///
/// `image` devuelve RGBA con alfa recto; `Pixmap` espera alfa premultiplicado.
/// Sin esta conversión, un PNG recortado con fondo transparente blanco se
/// convierte en un rectángulo blanco opaco al escalarlo.
/// Decodifica una imagen acotando dimensiones y píxeles totales antes de
/// entregar un búfer a rasterizar: los bytes suelen venir de archivos ajenos
/// (portada embebida, sidecar) y una imagen descomunal no debe agotar la memoria.
fn decode_bounded(bytes: &[u8]) -> Result<image::RgbaImage, PaintError> {
    const MAX_DIMENSION: u32 = 8192;
    const MAX_PIXELS: u64 = 64_000_000;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| PaintError::Image(e.to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| PaintError::Image(e.to_string()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(PaintError::Image(format!(
            "imagen demasiado grande: {w}x{h}"
        )));
    }
    Ok(img)
}

fn premultiply(img: &mut image::RgbaImage) {
    for px in img.pixels_mut() {
        let a = px[3] as u32;
        if a == 255 {
            continue;
        }
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
}

impl Raster {
    /// Crea el búfer que corresponde a una región de plantilla.
    ///
    /// Las capas se rasterizan al tamaño exacto de su región: así el bucle de
    /// fotogramas solo tiene que trasladarlas, nunca escalarlas en caliente.
    pub fn for_region(region: &kumbia_core::Region, frame_width: u32, frame_height: u32) -> Self {
        let (_, _, w, h) = region.to_pixels(frame_width, frame_height);
        Self::new(w.round() as u32, h.round() as u32)
    }

    /// Crea un búfer transparente.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("sin memoria para el lienzo"),
        }
    }

    /// Decodifica un PNG con alfa.
    pub fn from_png(bytes: &[u8]) -> Result<Self, PaintError> {
        let pixmap = Pixmap::decode_png(bytes).map_err(|e| PaintError::Image(e.to_string()))?;
        Ok(Self { pixmap })
    }

    /// Reescala el búfer al tamaño pedido.
    ///
    /// Se usa una sola vez al preparar la piel; el bucle de fotogramas nunca
    /// escala una imagen en caliente.
    pub fn resized(&self, width: u32, height: u32) -> Raster {
        let mut out = Raster::new(width, height);
        let sx = width as f32 / self.width() as f32;
        let sy = height as f32 / self.height() as f32;
        out.pixmap.draw_pixmap(
            0,
            0,
            self.pixmap.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..PixmapPaint::default()
            },
            Transform::from_scale(sx, sy),
            None,
        );
        out
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Bytes en orden R, G, B, A.
    pub fn data(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// RGBA con alfa recto (sin premultiplicar), para consumidores como el
    /// canvas del navegador que no aceptan alfa premultiplicado.
    ///
    /// Camino rápido: si todo el alfa es 255 (el caso del preview, cuyo
    /// fondo siempre es opaco), los bytes ya son rectos y solo se copian.
    /// Con transparencia se des-multiplica píxel a píxel.
    pub fn to_unpremultiplied_rgba(&self) -> Vec<u8> {
        let data = self.pixmap.data();
        if data.iter().skip(3).step_by(4).all(|&alpha| alpha == 255) {
            return data.to_vec();
        }
        let mut out = data.to_vec();
        for px in out.chunks_exact_mut(4) {
            let alpha = px[3] as u32;
            if alpha == 0 {
                px.copy_from_slice(&[0, 0, 0, 0]);
            } else if alpha < 255 {
                for channel in &mut px[..3] {
                    *channel = ((*channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        out
    }

    /// Codifica el búfer como PNG.
    pub fn encode_png(&self) -> Result<Vec<u8>, PaintError> {
        self.pixmap
            .encode_png()
            .map_err(|e| PaintError::Image(e.to_string()))
    }

    /// Tamaño en bytes de un búfer de ese tamaño.
    pub fn byte_len(width: u32, height: u32) -> usize {
        (width as usize) * (height as usize) * 4
    }

    /// Rellena todo el búfer con un color opaco.
    pub fn fill(&mut self, rgba: [u8; 4]) {
        self.pixmap.fill(color(rgba));
    }

    /// Copia otro búfer completo, sin mezcla.
    ///
    /// Es el caso del fondo: ya está compuesto y es opaco, así que cada
    /// fotograma empieza con una copia de memoria en vez de una composición
    /// alfa sobre ocho megabytes. La diferencia se nota en equipos lentos.
    pub fn copy_from(&mut self, src: &Raster) {
        if self.width() == src.width() && self.height() == src.height() {
            self.pixmap.data_mut().copy_from_slice(src.pixmap.data());
        }
    }

    /// Dibuja un rectángulo.
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: [u8; 4]) {
        let Some(rect) = Rect::from_xywh(x, y, w.max(0.0), h.max(0.0)) else {
            return;
        };
        self.pixmap.fill_rect(
            rect,
            &Paint {
                shader: resvg::tiny_skia::Shader::SolidColor(color(rgba)),
                ..Paint::default()
            },
            Transform::identity(),
            None,
        );
    }

    /// Estampa otra capa con desplazamiento y opacidad.
    ///
    /// Es la operación del bucle de fotogramas: todo lo demás se precalcula.
    pub fn draw(&mut self, src: &Raster, x: i32, y: i32, opacity: f32) {
        if opacity <= 0.0 {
            return;
        }
        self.pixmap.draw_pixmap(
            x,
            y,
            src.pixmap.as_ref(),
            &PixmapPaint {
                opacity: opacity.clamp(0.0, 1.0),
                ..PixmapPaint::default()
            },
            Transform::identity(),
            None,
        );
    }

    /// Dibuja solo la fracción izquierda de un raster.
    ///
    /// Es el barrido del karaoke: la capa ya pintada se recorta por ancho y se
    /// compone encima de la copia atenuada. Se recorta una sola vez por
    /// fotograma y solo sobre la línea activa, no sobre el cuadro completo.
    pub fn draw_wipe(&mut self, src: &Raster, x: i32, y: i32, opacity: f32, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        if fraction <= 0.0 || opacity <= 0.0 {
            return;
        }
        if fraction >= 1.0 {
            self.draw(src, x, y, opacity);
            return;
        }
        let width = (src.width() as f32 * fraction).round() as u32;
        if width == 0 {
            return;
        }
        if let Some(part) = src.crop(0, 0, width, src.height()) {
            self.draw(&part, x, y, opacity);
        }
    }

    /// Estampa una capa escalada y centrada en un punto.
    ///
    /// Se usa para el latido de la nota y para el cierre del canal: escalar en
    /// el momento evita tener que pre-rasterizar decenas de tamaños.
    pub fn draw_centered(
        &mut self,
        src: &Raster,
        center_x: f32,
        center_y: f32,
        scale: f32,
        opacity: f32,
    ) {
        if opacity <= 0.0 || scale <= 0.0 {
            return;
        }
        let w = src.width() as f32 * scale;
        let h = src.height() as f32 * scale;
        let transform = Transform::from_scale(scale, scale)
            .post_translate(center_x - w / 2.0, center_y - h / 2.0);
        self.pixmap.draw_pixmap(
            0,
            0,
            src.pixmap.as_ref(),
            &PixmapPaint {
                opacity: opacity.clamp(0.0, 1.0),
                ..PixmapPaint::default()
            },
            transform,
            None,
        );
    }

    /// Construye un búfer desde bytes de una imagen PNG o JPEG.
    ///
    /// Es lo que permite usar la portada embebida en el audio sin convertirla
    /// antes a un formato intermedio.
    ///
    /// Los bytes pueden venir de un tag o de un sidecar ajeno: la
    /// decodificación va acotada en dimensiones y píxeles totales.
    pub fn from_image_bytes(bytes: &[u8]) -> Result<Self, PaintError> {
        let mut img = decode_bounded(bytes)?;
        premultiply(&mut img);
        let (w, h) = img.dimensions();
        let mut raster = Raster::new(w, h);
        raster.pixmap.data_mut().copy_from_slice(img.as_raw());
        Ok(raster)
    }

    /// Genera un fondo ambiental cubriendo `width × height` con la imagen
    /// desenfocada. Trabaja sobre una miniatura para ser instantáneo y sin bandas.
    pub fn blurred_cover(
        bytes: &[u8],
        width: u32,
        height: u32,
        sigma: f32,
    ) -> Result<Self, PaintError> {
        Self::blurred_on_thumbnail(bytes, width, height, 240, sigma)
    }

    /// Como [`Raster::blurred_cover`], pero la intensidad `sigma` se mide en
    /// píxeles del lienzo final y el desenfoque se calcula sobre una miniatura
    /// mayor. Así el resultado es el mismo en la vista previa y en la exportación,
    /// y la imagen conserva sus formas en lugar de fundirse en un color plano.
    pub fn blurred_cover_sized(
        bytes: &[u8],
        width: u32,
        height: u32,
        sigma: f32,
        thumb_w: u32,
    ) -> Result<Self, PaintError> {
        let thumb_w = thumb_w.max(16);
        let thumb_h = (thumb_w as u64 * height.max(1) as u64 / width.max(1) as u64)
            .clamp(1, 4 * thumb_w as u64) as u32;
        let sigma_small = sigma * thumb_h as f32 / height.max(1) as f32;
        Self::blurred_on_thumbnail(bytes, width, height, thumb_w, sigma_small.max(0.0))
    }

    /// Núcleo compartido: miniatura `thumb_w` de ancho con encuadre cover y
    /// desenfoque de `sigma` **en píxeles de la miniatura**.
    fn blurred_on_thumbnail(
        bytes: &[u8],
        width: u32,
        height: u32,
        thumb_w: u32,
        sigma: f32,
    ) -> Result<Self, PaintError> {
        let mut img = decode_bounded(bytes)?;
        // El búfer de tiny-skia guarda alfa premultiplicado. Si la imagen trae
        // píxeles transparentes con RGB claro, copiarlos tal cual produce un
        // velo blanco al escalar o desenfocar.
        premultiply(&mut img);
        let (iw, ih) = img.dimensions();
        if iw == 0 || ih == 0 {
            return Err(PaintError::Image("imagen vacía".into()));
        }

        // Miniatura con proporción de salida (encuadre cover).
        let target_w = thumb_w;
        let target_h = (target_w as u64 * height.max(1) as u64 / width.max(1) as u64)
            .clamp(1, 4 * target_w as u64) as u32;
        let scale = f32::max(target_w as f32 / iw as f32, target_h as f32 / ih as f32);
        let scaled_w = (iw as f32 * scale).ceil().max(target_w as f32) as u32;
        let scaled_h = (ih as f32 * scale).ceil().max(target_h as f32) as u32;
        let resized = image::imageops::resize(
            &img,
            scaled_w,
            scaled_h,
            image::imageops::FilterType::Triangle,
        );
        let cx = (scaled_w.saturating_sub(target_w)) / 2;
        let cy = (scaled_h.saturating_sub(target_h)) / 2;
        let cropped = image::imageops::crop_imm(&resized, cx, cy, target_w, target_h).to_image();
        let blurred = image::imageops::fast_blur(&cropped, sigma);

        let mut small = Raster::new(target_w, target_h);
        small.pixmap.data_mut().copy_from_slice(blurred.as_raw());
        Ok(small.resized(width.max(1), height.max(1)))
    }

    /// Recorta una subregión. Devuelve `None` si queda fuera del búfer.
    pub fn crop(&self, x: i32, y: i32, w: u32, h: u32) -> Option<Raster> {
        if x < 0 || y < 0 || w == 0 || h == 0 {
            return None;
        }
        let mut out = Raster::new(w, h);
        out.pixmap.draw_pixmap(
            -x,
            -y,
            self.pixmap.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        Some(out)
    }

    /// Caja de tinta: rectángulo mínimo que contiene píxeles no transparentes.
    ///
    /// Se usa para recortar el aire que deja el texto y poder centrarlo sin
    /// adivinar métricas tipográficas.
    pub fn ink_bbox(&self) -> Option<(u32, u32, u32, u32)> {
        let (w, h) = (self.width(), self.height());
        let data = self.data();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);

        for y in 0..h {
            for x in 0..w {
                let a = data[((y * w + x) * 4 + 3) as usize];
                if a > 8 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        if min_x > max_x || min_y > max_y {
            return None;
        }
        Some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
    }
}

fn color(rgba: [u8; 4]) -> Color {
    Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Rasteriza un SVG a su tamaño natural.
pub fn rasterize(fonts: &Fonts, svg: &str) -> Result<Raster, PaintError> {
    rasterize_with(fonts, svg, Transform::identity(), None)
}

/// Rasteriza un SVG a la escala indicada.
///
/// Escalar en el rasterizado (no en el bitmap) mantiene los bordes limpios: es
/// lo que permite ajustar una línea larga al ancho de su región sin perder
/// calidad.
pub fn rasterize_scaled(fonts: &Fonts, svg: &str, scale: f32) -> Result<Raster, PaintError> {
    rasterize_with(fonts, svg, Transform::from_scale(scale, scale), None)
}

/// Rasteriza un SVG al tamaño exacto pedido.
///
/// Se usa para las capas de fondo: el manifiesto de la plantilla declara
/// regiones normalizadas y el asset se adapta al tamaño de salida sin tocar el
/// código del renderizador.
pub fn rasterize_sized(
    fonts: &Fonts,
    svg: &str,
    width: u32,
    height: u32,
) -> Result<Raster, PaintError> {
    let tree =
        usvg::Tree::from_str(svg, &fonts.options()).map_err(|e| PaintError::Svg(e.to_string()))?;
    let natural = tree.size();
    let sx = width as f32 / natural.width().max(1.0);
    let sy = height as f32 / natural.height().max(1.0);

    let mut raster = Raster::new(width.max(1), height.max(1));
    resvg::render(
        &tree,
        Transform::from_scale(sx, sy),
        &mut raster.pixmap.as_mut(),
    );
    Ok(raster)
}

fn rasterize_with(
    fonts: &Fonts,
    svg: &str,
    transform: Transform,
    size: Option<(u32, u32)>,
) -> Result<Raster, PaintError> {
    let tree =
        usvg::Tree::from_str(svg, &fonts.options()).map_err(|e| PaintError::Svg(e.to_string()))?;

    let natural = tree.size().to_int_size();
    let base = Transform::from_scale(transform.sx, transform.sy);
    let (w, h) = size.unwrap_or_else(|| {
        (
            (natural.width() as f32 * base.sx).ceil().max(1.0) as u32,
            (natural.height() as f32 * base.sy).ceil().max(1.0) as u32,
        )
    });

    let mut raster = Raster::new(w, h);
    resvg::render(&tree, base, &mut raster.pixmap.as_mut());
    Ok(raster)
}

/// Errores de pintura.
#[derive(Debug, Error)]
pub enum PaintError {
    #[error("el SVG no se pudo interpretar: {0}")]
    Svg(String),
    #[error("la fuente no se pudo cargar: {0}")]
    Font(String),
    #[error("la imagen no se pudo decodificar: {0}")]
    Image(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    fn fonts() -> Fonts {
        Fonts::bundled()
    }

    #[test]
    fn buffer_coherente() {
        let r = Raster::new(1920, 1080);
        assert_eq!(r.data().len(), 1920 * 1080 * 4);
        assert_eq!(r.width(), 1920);
        assert_eq!(r.height(), 1080);
    }

    #[test]
    fn relleno_y_tinta() {
        let mut r = Raster::new(100, 50);
        assert!(r.ink_bbox().is_none());
        r.fill_rect(10.0, 10.0, 20.0, 20.0, [255, 0, 0, 255]);
        let (x, y, w, h) = r.ink_bbox().expect("debe haber tinta");
        assert_eq!((x, y, w, h), (10, 10, 20, 20));
    }

    #[test]
    fn decodifica_y_reescala_un_png() {
        let bytes = include_bytes!("../../../templates/LYRICS_BASE/layers/wordmark.png");
        let logo = Raster::from_png(bytes).expect("el PNG debe decodificar");
        assert!(logo.width() > 100);
        assert!(logo.height() > 100);

        let small = logo.resized(64, 62);
        assert_eq!((small.width(), small.height()), (64, 62));
        assert!(small.ink_bbox().is_some());
        assert!(Raster::from_png(b"no es un png").is_err());
    }

    #[test]
    fn copia_un_buffer_completo() {
        let mut src = Raster::new(8, 4);
        src.fill([0xE8, 0x32, 0x6E, 0xFF]);
        let mut dst = Raster::new(8, 4);
        dst.copy_from(&src);
        assert_eq!(dst.data(), src.data());

        // Un tamaño distinto no debe corromper el destino.
        let mut other = Raster::new(2, 2);
        other.copy_from(&src);
        assert_eq!((other.width(), other.height()), (2, 2));
    }

    #[test]
    fn estampar_con_opacidad_cero_no_cambia_nada() {
        let mut dst = Raster::new(10, 10);
        dst.fill([0, 0, 0, 255]);
        let src = Raster::new(10, 10);
        let before = dst.data().to_vec();
        dst.draw(&src, 0, 0, 0.0);
        assert_eq!(dst.data(), before.as_slice());
    }

    #[test]
    fn rasteriza_un_svg() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
            <rect width="200" height="100" fill="#E8326E"/></svg>"##;
        let r = rasterize(&fonts(), svg).expect("el SVG debe rasterizarse");
        assert_eq!((r.width(), r.height()), (200, 100));
        assert!(r.ink_bbox().is_some());
    }

    #[test]
    fn escala_el_rasterizado() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
            <rect width="200" height="100" fill="#C6F24B"/></svg>"##;
        let r = rasterize_scaled(&fonts(), svg, 2.0).expect("debe escalar");
        assert_eq!((r.width(), r.height()), (400, 200));
    }

    #[test]
    fn las_fuentes_empaquetadas_rasterizan_texto() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="200">
            <text x="20" y="140" font-family="Sniglet" font-size="100" font-weight="800"
                  fill="#F4EFE2">Kumbia</text></svg>"##;
        let r = rasterize(&fonts(), svg).expect("el texto debe rasterizarse");
        let (_, _, w, h) = r.ink_bbox().expect("debe haber tinta");
        assert!(w > 200, "la fuente debe medir, llegó {w}");
        assert!(h > 50, "la fuente debe tener altura, llegó {h}");
    }

    #[test]
    fn rasteriza_a_un_tamano_exacto() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
            <rect width="200" height="100" fill="#E8326E"/></svg>"##;
        let r = rasterize_sized(&fonts(), svg, 640, 360).expect("debe adaptarse");
        assert_eq!((r.width(), r.height()), (640, 360));
    }

    #[test]
    fn recorta() {
        let mut r = Raster::new(100, 100);
        r.fill_rect(25.0, 25.0, 10.0, 10.0, [255, 255, 255, 255]);
        let c = r.crop(20, 20, 30, 30).expect("el recorte debe existir");
        assert_eq!((c.width(), c.height()), (30, 30));
        let (x, y, _, _) = c.ink_bbox().expect("debe conservar la tinta");
        assert_eq!((x, y), (5, 5));
    }

    #[test]
    fn el_barrido_solo_copia_la_fraccion_izquierda() {
        let mut src = Raster::new(100, 10);
        src.fill_rect(0.0, 0.0, 100.0, 10.0, [255, 0, 0, 255]);
        let mut dst = Raster::new(100, 10);
        dst.draw_wipe(&src, 0, 0, 1.0, 0.5);
        let alpha = |x: usize| dst.data()[x * 4 + 3];
        assert_eq!(alpha(10), 255, "la mitad izquierda debe estar pintada");
        assert_eq!(alpha(90), 0, "la mitad derecha debe quedar vacía");
    }

    /// Portada de prueba: mitad izquierda roja, mitad derecha azul.
    fn two_tone_png() -> Vec<u8> {
        let img = image::RgbaImage::from_fn(200, 200, |x, _| {
            if x < 100 {
                image::Rgba([220, 40, 40, 255])
            } else {
                image::Rgba([40, 60, 220, 255])
            }
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(img.as_raw(), 200, 200, image::ExtendedColorType::Rgba8)
            .expect("el PNG de prueba debe codificar");
        bytes.into_inner()
    }

    fn rgb(raster: &Raster, x: usize, y: usize) -> [i32; 3] {
        let i = (y * raster.width() as usize + x) * 4;
        let d = raster.data();
        [d[i] as i32, d[i + 1] as i32, d[i + 2] as i32]
    }

    #[test]
    fn el_desenfoque_ambiental_conserva_los_colores_de_la_portada() {
        // Sigma de 75 px sobre un lienzo de 1080: la imagen sigue reconociéndose.
        let board = Raster::blurred_cover_sized(&two_tone_png(), 1920, 1080, 75.0, 640)
            .expect("desenfoque");
        assert_eq!((board.width(), board.height()), (1920, 1080));
        let left = rgb(&board, 96, 540);
        let right = rgb(&board, 1824, 540);
        assert!(
            left[0] - left[2] > 60,
            "la izquierda debe seguir roja, llegó {left:?}"
        );
        assert!(
            right[2] - right[0] > 60,
            "la derecha debe seguir azul, llegó {right:?}"
        );
    }

    #[test]
    fn el_desenfoque_ambiental_borra_los_bordes_duros() {
        let board = Raster::blurred_cover_sized(&two_tone_png(), 1920, 1080, 75.0, 640)
            .expect("desenfoque");
        let mut max_step = 0;
        for x in 1..board.width() as usize {
            let a = rgb(&board, x - 1, 540);
            let b = rgb(&board, x, 540);
            for c in 0..3 {
                max_step = max_step.max((a[c] - b[c]).unsigned_abs());
            }
        }
        assert!(
            max_step <= 12,
            "no debe quedar borde duro entre columnas, salto máximo {max_step}"
        );
    }

    #[test]
    fn el_desenfoque_ambiental_no_depende_de_la_resolucion() {
        let bytes = two_tone_png();
        let full = Raster::blurred_cover_sized(&bytes, 1920, 1080, 75.0, 640).expect("desenfoque");
        let half = Raster::blurred_cover_sized(&bytes, 960, 540, 37.5, 640).expect("desenfoque");
        for (fx, fy) in [(0.05, 0.5), (0.3, 0.2), (0.95, 0.8)] {
            let a = rgb(&full, (fx * 1920.0) as usize, (fy * 1080.0) as usize);
            let b = rgb(&half, (fx * 960.0) as usize, (fy * 540.0) as usize);
            for c in 0..3 {
                assert!(
                    (a[c] - b[c]).abs() <= 6,
                    "en ({fx}, {fy}) el color cambia con la resolución: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn el_png_codificado_vuelve_a_decodificar_igual() {
        let mut r = Raster::new(12, 8);
        r.fill_rect(2.0, 1.0, 6.0, 4.0, [200, 30, 90, 255]);
        let bytes = r.encode_png().expect("codifica");
        let back = Raster::from_png(&bytes).expect("decodifica");
        assert_eq!(back.data(), r.data());
    }

    #[test]
    fn el_rgba_recto_desmultiplica_y_respeta_los_opacos() {
        let mut r = Raster::new(2, 1);
        // Premultiplicados: (64,32,16,128) y un opaco (200,30,90,255).
        r.pixmap
            .data_mut()
            .copy_from_slice(&[64, 32, 16, 128, 200, 30, 90, 255]);
        assert_eq!(
            r.to_unpremultiplied_rgba(),
            vec![128, 64, 32, 128, 200, 30, 90, 255]
        );
    }
}
