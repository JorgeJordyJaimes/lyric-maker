//! Fondo y cabecera de Retrato (panel dividido): panel de datos con
//! degradado configurable, metadatos, título grande y controles.
//! Son métodos del Renderer en su propio módulo; el estado sigue
//! viviendo en el struct padre.

use super::*;

impl Renderer {
    /// Fondo de Retrato: panel izquierdo para la portada y panel derecho con
    /// el degradado configurable de la familia.
    pub(super) fn build_split_board(&self, artwork: Option<&Raster>) -> Raster {
        let (top, glow) = gradient_colors(&self.gradient, artwork);
        let top_rgb = parse_hex_color(&top).unwrap_or([8, 8, 10]);
        let darkest = rgb_hex(mix_rgb(top_rgb, [0, 0, 0], 0.82));
        let left_base = mix_rgb(top_rgb, [0, 0, 0], 0.86);
        let (x1, y1, x2, y2) = self.gradient.direction.vector();
        let intensity = self.gradient.intensity.clamp(0.15, 1.0);
        let top_alpha = 0.55 + intensity * 0.35;
        let glow_alpha = 0.16 + intensity * 0.28;
        let glow_mid = glow_alpha * 0.30;
        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        // En horizontal el panel derecho ocupa la mitad del ancho; en vertical
        // la portada va arriba y el panel de datos ocupa la mitad inferior.
        let vertical = h > w;
        let split = if vertical { h * 0.5 } else { w * 0.5 };
        let panel_x = if vertical { 0.0 } else { split };
        let panel_y = if vertical { split } else { 0.0 };
        let panel_w = if vertical { w } else { w - split };
        let panel_h = if vertical { h - split } else { h };
        let glow_cy = if vertical {
            (split + panel_h * 0.32) / h
        } else {
            0.32
        };
        let divider = if vertical {
            format!(
                r##"<rect x="0" y="{split}" width="{w}" height="1" fill="#FFFFFF" opacity="0.05"/>"##,
                split = split,
                w = w,
            )
        } else {
            format!(
                r##"<rect x="{split}" y="0" width="1" height="{h}" fill="#FFFFFF" opacity="0.05"/>"##,
                split = split,
                h = h,
            )
        };
        let content_x = self.progress.x;
        let content_w = self.progress.w;
        let header_line = self
            .ficha_region
            .map(|region| region.y + region.h + h * 0.015)
            .unwrap_or(h * 0.21);
        let player_line = self.progress.y - h * 0.012;
        let mut board = Raster::new(self.spec.width, self.spec.height);
        board.fill([left_base[0], left_base[1], left_base[2], 255]);

        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
  <defs>
    <linearGradient id="panel" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">
      <stop offset="0" stop-color="{glow}" stop-opacity="{top_alpha:.2}"/>
      <stop offset="0.45" stop-color="{top}" stop-opacity="1"/>
      <stop offset="1" stop-color="{darkest}" stop-opacity="1"/>
    </linearGradient>
    <radialGradient id="glow" cx="0.52" cy="{glow_cy}" r="0.62">
      <stop offset="0" stop-color="{glow}" stop-opacity="{glow_alpha:.2}"/>
      <stop offset="0.6" stop-color="{glow}" stop-opacity="{glow_mid:.2}"/>
      <stop offset="1" stop-color="{glow}" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="scrim" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#000000" stop-opacity="0.10"/>
      <stop offset="0.55" stop-color="#000000" stop-opacity="0.18"/>
      <stop offset="1" stop-color="#000000" stop-opacity="0.30"/>
    </linearGradient>
  </defs>
  <rect x="{panel_x}" y="{panel_y}" width="{panel_w}" height="{panel_h}" fill="url(#panel)"/>
  <rect x="{panel_x}" y="{panel_y}" width="{panel_w}" height="{panel_h}" fill="url(#glow)"/>
  <rect x="{panel_x}" y="{panel_y}" width="{panel_w}" height="{panel_h}" fill="url(#scrim)"/>
  {divider}
  <rect x="{content_x}" y="{header_line}" width="{content_w}" height="1" fill="#FFFFFF" opacity="0.06"/>
  <rect x="{content_x}" y="{player_line}" width="{content_w}" height="1" fill="#FFFFFF" opacity="0.08"/>
</svg>"##,
            w = w,
            h = h,
            panel_x = panel_x,
            panel_y = panel_y,
            panel_w = panel_w,
            panel_h = panel_h,
            glow_cy = glow_cy,
            divider = divider,
            content_x = content_x,
            content_w = content_w,
            header_line = header_line,
            player_line = player_line,
            x1 = x1,
            y1 = y1,
            x2 = x2,
            y2 = y2,
            top_alpha = top_alpha,
            glow_alpha = glow_alpha,
            glow_mid = glow_mid,
            top = escape_xml(&top),
            glow = escape_xml(&glow),
            darkest = darkest,
        );
        if let Ok(overlay) = rasterize_sized(&self.fonts, &svg, self.spec.width, self.spec.height) {
            board.draw(&overlay, 0, 0, 1.0);
        } else {
            self.warn("el tablero de Retrato no se pudo rasterizar");
        }
        board
    }

    /// Reparte los datos del header de Retrato sin cambiar la caja del texto.
    pub(super) fn split_header_spec(&self, meta: &Meta) -> SplitHeaderSpec {
        let artist = clean(&meta.artist).map(str::to_string);
        let album = clean(&meta.album).map(str::to_string);
        let year = meta.year.map(|value| value.to_string());
        let label = clean(&meta.label)
            .or_else(|| clean(&meta.catalog))
            .map(str::to_string);
        let title = clean(&meta.title).map(str::to_string);
        let visible = self.ficha_level != FichaLevel::Hidden;
        let mut parts = Vec::new();
        if visible && self.ficha_level == FichaLevel::Full {
            if let Some(artist) = artist {
                parts.push((SplitMetaPart::Artist, artist));
            }
            if let Some(album) = album {
                let same_as_title = title
                    .as_deref()
                    .map(|title| album.trim().eq_ignore_ascii_case(title.trim()))
                    .unwrap_or(false);
                if !same_as_title {
                    parts.push((SplitMetaPart::Album, album));
                }
            }
            if let Some(year) = year {
                parts.push((SplitMetaPart::Year, year));
            }
            if let Some(label) = label {
                parts.push((SplitMetaPart::Label, label));
            }
        }
        SplitHeaderSpec {
            meta: parts,
            title: if visible { title.clone() } else { None },
            now_playing: if visible { None } else { title },
        }
    }

    /// Construye el header completo de Retrato.
    pub(super) fn build_split_header(&self, meta: &Meta) -> Option<SplitHeader> {
        let spec = self.split_header_spec(meta);
        let mut items = Vec::new();
        let mut title = None;
        let base = (self.spec.height as f32 * 0.016).clamp(12.0, 22.0) * self.group_scale();
        let gap = base * 0.35;

        if let Some(region) = self.ficha_region.map(|r| self.scaled_meta_region(r)) {
            // El título va primero; los metadatos van debajo.
            let meta_reserved = base * 2.2;
            let title_region = Pixels {
                x: region.x,
                y: region.y,
                w: region.w,
                h: (region.h - meta_reserved).max(1.0),
            };
            title = spec
                .title
                .as_deref()
                .and_then(|text| self.build_split_title(text, title_region))
                .map(|art| (Arc::new(art), title_region.x, title_region.y));
            let meta_top = title
                .as_ref()
                .map(|(art, _, y)| *y + art.height() as f32 + base * 0.6)
                .unwrap_or(region.y);

            let parts: Vec<Arc<Raster>> = spec
                .meta
                .iter()
                .filter_map(|(kind, text)| {
                    let scale = match kind {
                        SplitMetaPart::Artist => self.editorial.artist_scale,
                        SplitMetaPart::Album => self.editorial.meta_scales[0],
                        SplitMetaPart::Year => self.editorial.meta_scales[2],
                        SplitMetaPart::Label => self.editorial.meta_scales[1],
                    }
                    .clamp(0.6, 1.6);
                    let size = (base * scale).max(8.0);
                    let color = self.meta_color(kind.field(), "#A6A6A6");
                    self.editorial_text_art(text, size, 500, &color, region.w)
                        .map(Arc::new)
                })
                .collect();
            let line_h = parts
                .iter()
                .map(|art| art.height() as f32)
                .fold(base, f32::max);
            let slash = self
                .editorial_text_art("/", base, 500, "#A6A6A6", region.w)
                .map(Arc::new);
            let slash_w = slash
                .as_ref()
                .map(|art| art.width() as f32)
                .unwrap_or(base * 0.5);
            let mut x = region.x;
            for (index, art) in parts.iter().enumerate() {
                let y = meta_top + (line_h - art.height() as f32) / 2.0;
                items.push((art.clone(), x, y));
                x += art.width() as f32;
                if index + 1 < parts.len() {
                    x += gap;
                    if let Some(slash) = &slash {
                        let sy = meta_top + (line_h - slash.height() as f32) / 2.0;
                        items.push((slash.clone(), x, sy));
                        x += slash_w + gap;
                    } else {
                        x += gap;
                    }
                }
            }

            let right = x;
            let used = (right - region.x).max(1.0);
            let scale = (region.w / used).min(1.0);
            if scale < 1.0 {
                for (art, x, y) in &mut items {
                    let width = (art.width() as f32 * scale).round().max(1.0) as u32;
                    let height = (art.height() as f32 * scale).round().max(1.0) as u32;
                    *art = Arc::new(art.resized(width, height));
                    *x = region.x + (*x - region.x) * scale;
                    *y = meta_top + (*y - meta_top) * scale;
                }
            }
        }

        let now_playing = spec.now_playing.as_deref().and_then(|text| {
            let size = (self.spec.height as f32 * 0.018).clamp(12.0, 22.0)
                * self.editorial.title_scale.clamp(0.6, 1.6);
            let color = self.meta_color(MetaField::Title, "#E8E8E8");
            self.editorial_text_art(text, size, 500, &color, self.progress.w * 0.62)
                .map(Arc::new)
        });

        if items.is_empty() && title.is_none() && now_playing.is_none() {
            return None;
        }
        Some(SplitHeader {
            meta: items,
            title,
            now_playing,
        })
    }

    /// Título de la canción en Retrato, un poco más grande que los metadatos.
    pub(super) fn build_split_title(&self, text: &str, region: Pixels) -> Option<Raster> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let base = (self.spec.height as f32 * 0.016).clamp(12.0, 22.0);
        let size = (base * 1.7).clamp(20.0, 48.0)
            * self.editorial.title_scale.clamp(0.6, 1.6)
            * self.group_scale();
        let mut first = text.to_string();
        let mut second = None;
        let count = text.chars().count();
        if count > 18 {
            let chars: Vec<char> = text.chars().collect();
            let mid = count / 2;
            let mut at = None;
            for offset in 0..mid {
                let left = mid - offset;
                if chars[left] == ' ' {
                    at = Some(left);
                    break;
                }
                let right = mid + offset;
                if right < chars.len() && chars[right] == ' ' {
                    at = Some(right);
                    break;
                }
            }
            if let Some(at) = at {
                first = chars[..at].iter().collect::<String>().trim().to_string();
                second = Some(chars[at..].iter().collect::<String>().trim().to_string());
            }
        }
        let family = font_family(&self.lyric_font.family);
        let line_step = size * 1.05 * self.lyric_layout.line_height.clamp(0.8, 1.4);
        let height = if second.is_some() {
            size * 1.45 + line_step
        } else {
            size * 1.45
        };
        let base1 = size * 1.05;
        let base2 = base1 + line_step;
        let title_color = self.meta_color(MetaField::Title, "#F2F2F2");
        let second_svg = second
            .as_deref()
            .map(|line| {
                format!(
                    r##"<text x="0" y="{base2}" font-family="{family}" font-weight="700" font-size="{size}" fill="{title_color}">{line}</text>"##,
                    line = escape_xml(line),
                )
            })
            .unwrap_or_default();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="{height}">
  <text x="0" y="{base1}" font-family="{family}" font-weight="700" font-size="{size}" fill="{title_color}">{first}</text>
  {second_svg}
</svg>"##,
            first = escape_xml(&first),
        );
        self.fit_art_with(&svg, region.w, Some(region.h))
    }

    /// Dibuja los metadatos y el título grande de Retrato.
    pub(super) fn draw_split_header(&mut self) {
        let Some(header) = self.split_header.as_ref() else {
            return;
        };
        for (art, x, y) in &header.meta {
            self.canvas.draw(art, *x as i32, *y as i32, 0.92);
        }
        if let Some((title, x, y)) = &header.title {
            self.canvas.draw(title, *x as i32, *y as i32, 1.0);
        }
    }
}
