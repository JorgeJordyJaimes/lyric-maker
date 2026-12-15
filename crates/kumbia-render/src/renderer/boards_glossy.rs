//! Fondo y cabecera del reproductor glossy (Discografía): portada
//! difuminada, vidrio oscuro, barra de transporte y fila de metadatos.
//! Son métodos del Renderer en su propio módulo; el estado sigue
//! viviendo en el struct padre.

use super::*;

impl Renderer {
    /// Fondo del reproductor glossy: portada difuminada, vidrio oscuro y barra
    /// de transporte. Los tres colores siguen saliendo de la variación editorial.
    pub(super) fn build_glossy_board(
        &self,
        artwork_bytes: Option<&[u8]>,
        decoded: Option<&Raster>,
    ) -> Raster {
        let (editorial_bg, support, _) = self.editorial.resolved();
        let editorial_bg_hex = rgb_hex(editorial_bg);
        // La portada es la fuente cromática: dos acentos dominantes alimentan
        // el degradado y el resplandor. Si es monocroma, cae al fondo editorial.
        // La paleta se extrae de la decodificación ya hecha en `with_media`;
        // el desenfocado del fondo sigue trabajando sobre los bytes (es otra
        // pasada de `kumbia-paint`, no una decodificación repetida aquí).
        let (top, glow) = decoded
            .and_then(dominant_palette)
            .map(|(primary, secondary)| accent_colors(primary, secondary))
            .unwrap_or_else(|| (editorial_bg_hex.clone(), self.editorial.glossy_accent()));
        let top_rgb = parse_hex_color(&top).unwrap_or(editorial_bg);
        let darker = rgb_hex(mix_rgb(top_rgb, [0, 0, 0], 0.76));
        let base = mix_rgb(top_rgb, [0, 0, 0], 0.82);
        let glow_rgb = parse_hex_color(&glow).unwrap_or([0xE9, 0x71, 0x3D]);
        let ink = parse_hex_color(&self.editorial.glossy_ink()).unwrap_or([0xF4, 0xEF, 0xE2]);

        // Con fondo ambiental la portada es la única fuente de color: se
        // desenfoca sobre una miniatura mayor para que sus formas sobrevivan.
        // Sin él, el desenfoque fuerte la reduce a un color plano.
        let (width, height) = (self.spec.width, self.spec.height);
        let blurred = match self.ambient {
            Some(ambient) => artwork_bytes.and_then(|bytes| {
                Raster::blurred_cover_sized(bytes, width, height, ambient.blur * height as f32, 640)
                    .ok()
            }),
            None => artwork_bytes
                .and_then(|bytes| Raster::blurred_cover(bytes, width, height, 22.0).ok()),
        };
        let mut board = blurred.unwrap_or_else(|| {
            let mut raster = Raster::new(self.spec.width, self.spec.height);
            raster.fill([base[0], base[1], base[2], 255]);
            raster
        });

        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        let bar_top = self.glossy_bar_top();
        let bar_bottom = self.glossy_bar_bottom();
        let cover_cx = self
            .artwork_region
            .map(|r| ((r.x + r.w / 2.0) / w).clamp(0.0, 1.0))
            .unwrap_or(0.25);
        let cover_cy = self
            .artwork_region
            .map(|r| ((r.y + r.h / 2.0) / h).clamp(0.0, 1.0))
            .unwrap_or(0.42);
        let lyric_cx = ((self.lyric.x + self.lyric.w / 2.0) / w).clamp(0.0, 1.0);
        let lyric_cy = ((self.lyric.y + self.lyric.h / 2.0) / h).clamp(0.0, 1.0);
        // El velo oscuro garantiza la lectura; su techo lo fija `shade`. El
        // resplandor de acento solo existe cuando no hay textura que mostrar:
        // encima de la portada difuminada tapa justo los colores que ella aporta.
        let shade = match self.ambient {
            Some(ambient) => ambient.shade.clamp(0.0, 0.9),
            None => 0.68,
        };
        let glow_opacity = if self.ambient.is_some() { 0.0 } else { 0.14 };
        let mut shapes = String::new();
        shapes.push_str(&format!(
            r#"<rect x="0" y="{bar_top}" width="{w}" height="{bar_h}" fill="{darker}" opacity="0.94"/>
<rect x="0" y="{bar_top}" width="{w}" height="1.5" fill="{ink}" opacity="0.18"/>"#,
            bar_top = bar_top,
            bar_h = bar_bottom - bar_top,
            w = w,
            darker = darker,
            ink = rgb_hex(ink),
        ));

        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
  <defs>
    <linearGradient id="tint" x1="0" y1="0" x2="0.15" y2="1">
      <stop offset="0" stop-color="#000000" stop-opacity="{tint_top:.3}"/>
      <stop offset="0.48" stop-color="#000000" stop-opacity="{tint_mid:.3}"/>
      <stop offset="1" stop-color="#000000" stop-opacity="{shade:.3}"/>
    </linearGradient>
    <linearGradient id="top" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#000000" stop-opacity="0.30"/>
      <stop offset="1" stop-color="#000000" stop-opacity="0"/>
    </linearGradient>
    <radialGradient id="lyric" cx="{lyric_cx}" cy="{lyric_cy}" r="0.62">
      <stop offset="0" stop-color="#000000" stop-opacity="0.28"/>
      <stop offset="0.55" stop-color="#000000" stop-opacity="0.10"/>
      <stop offset="1" stop-color="#000000" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="glow" cx="{cover_cx}" cy="{cover_cy}" r="0.62">
      <stop offset="0" stop-color="{accent}" stop-opacity="{glow_opacity:.3}"/>
      <stop offset="0.65" stop-color="{accent}" stop-opacity="{glow_faint:.3}"/>
      <stop offset="1" stop-color="{accent}" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="vignette" cx="0.5" cy="0.45" r="0.78">
      <stop offset="0.55" stop-color="#000000" stop-opacity="0"/>
      <stop offset="1" stop-color="#000000" stop-opacity="0.42"/>
    </radialGradient>
    <linearGradient id="sheen" x1="0" y1="0" x2="0.9" y2="1">
      <stop offset="0" stop-color="{support}" stop-opacity="0.08"/>
      <stop offset="0.45" stop-color="{support}" stop-opacity="0.02"/>
      <stop offset="1" stop-color="{support}" stop-opacity="0"/>
    </linearGradient>
  </defs>
  <rect width="{w}" height="{h}" fill="url(#tint)"/>
  <rect width="{w}" height="{top_h}" fill="url(#top)"/>
  <rect width="{w}" height="{h}" fill="url(#lyric)"/>
  <rect width="{w}" height="{h}" fill="url(#glow)"/>
  <rect width="{w}" height="{h}" fill="url(#vignette)"/>
  <rect width="{w}" height="{h}" fill="url(#sheen)"/>
  {shapes}
</svg>"##,
            w = w,
            h = h,
            top_h = h * 0.22,
            accent = rgb_hex(glow_rgb),
            glow_opacity = glow_opacity,
            glow_faint = glow_opacity * 0.03 / 0.14,
            tint_top = shade * 0.40 / 0.68,
            tint_mid = shade * 0.55 / 0.68,
            shade = shade,
            support = rgb_hex(support),
            cover_cx = cover_cx,
            cover_cy = cover_cy,
            lyric_cx = lyric_cx,
            lyric_cy = lyric_cy,
            shapes = shapes,
        );
        if let Ok(overlay) = rasterize_sized(&self.fonts, &svg, self.spec.width, self.spec.height) {
            board.draw(&overlay, 0, 0, 1.0);
        } else {
            self.warn("el vidrio del reproductor glossy no se pudo rasterizar");
        }
        board
    }

    /// Arriba de la barra de transporte, en píxeles.
    pub(super) fn glossy_bar_top(&self) -> f32 {
        let h = self.spec.height as f32;
        if self.spec.width >= self.spec.height {
            h * 0.84
        } else {
            h * 0.79
        }
    }

    /// Abajo de la barra de transporte. En vertical se deja libre la zona de
    /// seguridad de Shorts; en horizontal la barra llega al borde del cuadro.
    pub(super) fn glossy_bar_bottom(&self) -> f32 {
        let h = self.spec.height as f32;
        if self.spec.width >= self.spec.height {
            h
        } else {
            h * 0.85
        }
    }

    /// Datos de la cabecera glossy, en orden, con su tamaño y peso.
    ///
    /// El texto se conserva tal como viene del archivo: la plantilla no
    /// cambia mayúsculas ni agrega separadores a los extremos.
    pub(super) fn glossy_header_fields(&self, meta: &Meta) -> Vec<(String, f32, u16, MetaField)> {
        let Some(region) = self.ficha_region else {
            return Vec::new();
        };
        if self.ficha_level == FichaLevel::Hidden {
            return Vec::new();
        }
        let base_size = (region.h * 0.40).max(10.0) * self.group_scale();
        let mut fields: Vec<(String, f32, u16, MetaField)> = Vec::new();

        if let Some(title) = clean(&meta.title) {
            let size = (base_size * self.editorial.title_scale.clamp(0.6, 1.6)).max(10.0);
            fields.push((title.to_string(), size, 700, MetaField::Title));
        }
        if let Some(artist) = clean(&meta.artist) {
            let size = (base_size * self.editorial.artist_scale.clamp(0.6, 1.6)).max(8.0);
            fields.push((artist.to_string(), size, 600, MetaField::Artist));
        }
        if self.ficha_level == FichaLevel::Full {
            if let Some(album) = clean(&meta.album) {
                let size = (base_size * self.editorial.meta_scales[0].clamp(0.6, 1.6)).max(8.0);
                fields.push((album.to_string(), size, 600, MetaField::Album));
            }
            if let Some(label) = clean(&meta.label).or_else(|| clean(&meta.catalog)) {
                let size = (base_size * self.editorial.meta_scales[1].clamp(0.6, 1.6)).max(8.0);
                fields.push((label.to_string(), size, 500, MetaField::Label));
            }
            if let Some(year) = meta.year {
                let size = (base_size * self.editorial.meta_scales[2].clamp(0.6, 1.6)).max(8.0);
                fields.push((year.to_string(), size, 500, MetaField::Year));
            }
        }
        fields
    }

    /// Cabecera del reproductor glossy: todos los datos en una sola fila,
    /// separados por barras verticales y al mismo tamaño por defecto.
    pub(super) fn build_glossy_header(&self, meta: &Meta) -> Option<GlossyHeader> {
        // Se compone sobre la región escalada: si no, al encajar los datos en
        // el ancho original el tamaño pedido se deshace, y el espacio de un
        // dato ausente no lo aprovecha ninguno de los presentes.
        let region = self.scaled_meta_region(self.ficha_region?);
        let ink = self.editorial.glossy_ink();
        let base_size = (region.h * 0.40).max(10.0);
        let fields = self.glossy_header_fields(meta);
        if fields.is_empty() {
            return None;
        }

        let mut arts: Vec<Raster> = fields
            .iter()
            .filter_map(|(text, size, weight, field)| {
                let color = self.meta_color(*field, &ink);
                self.editorial_text_art(text, *size, *weight, &color, region.w)
            })
            .collect();
        if arts.is_empty() {
            return None;
        }

        let bar_w = (self.spec.width as f32 * 0.0012).max(1.5);
        let min_gap = (base_size * 0.35).max(8.0);
        let count = arts.len();
        let bars_count = count.saturating_sub(1);
        let gaps = bars_count * 2;
        let sum = arts.iter().map(|a| a.width() as f32).sum::<f32>();
        let fixed = bars_count as f32 * bar_w + gaps as f32 * min_gap;
        let scale = if sum + fixed > region.w {
            ((region.w - fixed).max(1.0) / sum).min(1.0)
        } else {
            1.0
        };
        if scale < 1.0 {
            for art in &mut arts {
                // Con suelo, nunca con redondeo: redondear cada arte hacia
                // arriba puede pasar el ancho total de la región.
                let w = (art.width() as f32 * scale).floor().max(1.0) as u32;
                let h = (art.height() as f32 * scale).floor().max(1.0) as u32;
                *art = art.resized(w, h);
            }
        }
        let sum_scaled = arts.iter().map(|a| a.width() as f32).sum::<f32>();
        let gap = if gaps > 0 {
            ((region.w - sum_scaled - bars_count as f32 * bar_w) / gaps as f32).max(min_gap)
        } else {
            0.0
        };

        let max_h = arts.iter().map(|a| a.height()).max().unwrap_or(1) as f32;
        let row_h = (max_h * 1.15).max(base_size);
        let row_top = region.y + (region.h - row_h) / 2.0;
        let bar_h = (row_h * 0.72).max(8.0);
        let bar_y = row_top + (row_h - bar_h) / 2.0;

        let mut items = Vec::new();
        let mut bars = Vec::new();
        let mut x = region.x;
        for (index, art) in arts.into_iter().enumerate() {
            let top = row_top + (row_h - art.height() as f32) / 2.0;
            let width = art.width() as f32;
            items.push((Arc::new(art), x, top, 0.78));
            x += width;
            if index + 1 < count {
                x += gap;
                bars.push((x, bar_y, bar_h));
                x += bar_w + gap;
            }
        }

        Some(GlossyHeader { items, bars })
    }

    pub(super) fn draw_glossy_header(&mut self) {
        let Some(header) = self.glossy_header.clone() else {
            return;
        };
        for (art, x, y, opacity) in header.items {
            self.canvas.draw(&art, x as i32, y as i32, opacity);
        }
        let ink = parse_hex_color(&self.editorial.glossy_ink()).unwrap_or([0xF4, 0xEF, 0xE2]);
        let width = (self.spec.width as f32 * 0.0012).max(1.5);
        for (x, y, h) in header.bars {
            self.canvas
                .fill_rect(x, y, width, h, [ink[0], ink[1], ink[2], 115]);
        }
    }
}
