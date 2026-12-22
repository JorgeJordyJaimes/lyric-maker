//! Construcción del SVG de las líneas de letra.

use kumbia_core::TextAlign;
use kumbia_paint::font_family;

use super::color::{mix_rgb, parse_hex_color, rgb_hex};
use super::style::{Look, LyricStyle};
use super::{escape_xml, MAGENTA, NEXT_INK, ORANGE};

/// Variante visual de una línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Variant {
    /// Línea activa: tratamiento completo.
    Active,
    /// Vecina: plana y atenuada.
    Next,
}

/// Estilo tipográfico resuelto para una línea de letra.
pub(super) struct LineStyle<'a> {
    pub(super) look: &'a Look,
    pub(super) family: &'a str,
    pub(super) weight: u16,
    /// Radio del refuerzo de glifo, como fracción del tamaño de letra.
    pub(super) faux: f32,
    /// Color manual ya validado de la línea activa; `None` usa la paleta del estilo.
    pub(super) color: Option<&'a str>,
    /// Color manual ya validado de las líneas siguiente/anterior.
    pub(super) next_color: Option<&'a str>,
    pub(super) align: TextAlign,
    pub(super) line_height: f32,
    /// Espaciado entre caracteres, en píxeles.
    pub(super) tracking: f32,
    /// Contorno propio de la familia Editorial.
    pub(super) ink: Option<String>,
    /// Multiplicador del contorno (1.0 = el de siempre).
    pub(super) stroke_scale: f32,
    /// Grados de inclinación; la familia Editorial va recta.
    pub(super) rotation: f32,
}

impl LineStyle<'_> {
    /// Relleno del texto: paleta del look o color manual.
    ///
    /// Con color manual se derivan claro/medio/oscuro para que degradado,
    /// neón y sombra sigan teniendo contraste sin perder el color elegido.
    fn colors(&self) -> ([String; 3], String) {
        let palette = self.look.palette;
        let ink = self.ink.clone().unwrap_or_else(|| palette.ink.to_string());
        if let Some(base) = self.color.and_then(parse_hex_color) {
            let light = mix_rgb(base, [255, 255, 255], 0.35);
            let dark = mix_rgb(base, [0, 0, 0], 0.45);
            ([rgb_hex(light), rgb_hex(base), rgb_hex(dark)], ink)
        } else {
            (
                [
                    palette.a.to_string(),
                    palette.b.to_string(),
                    palette.c.to_string(),
                ],
                ink,
            )
        }
    }

    /// Punto de anclaje de una fila. El margen evita que el primer glifo se
    /// recorte contra el borde del SVG.
    fn anchor_x(&self, width: f32, size: f32) -> (f32, &'static str) {
        let margin = (size * 0.25).max(4.0);
        match self.align {
            TextAlign::Left => (margin, "start"),
            TextAlign::Center => (width / 2.0, "middle"),
            TextAlign::Right => (width - margin, "end"),
        }
    }
}

/// Atributo que activa el filtro de grosor, o vacío si el peso es normal.
pub(super) fn weight_attr(style: &LineStyle<'_>) -> &'static str {
    if style.faux > 0.0 {
        r#" filter="url(#b)""#
    } else {
        ""
    }
}

/// Definición del filtro que dilata el glifo para simular negrita.
///
/// Las fuentes empaquetadas tienen una sola cara: `font-weight` no basta.
/// `feMorphology` engrosa el trazo y el relleno a la vez, sin el fleco de
/// color que dejaba la técnica de dibujar el texto dos veces.
pub(super) fn weight_filter(style: &LineStyle<'_>, size: f32) -> String {
    if style.faux <= 0.0 {
        return String::new();
    }
    format!(
        r#"<filter id="b" x="-15%" y="-15%" width="130%" height="130%"><feMorphology operator="dilate" radius="{:.2}"/></filter>"#,
        size * style.faux
    )
}

/// Una fila del rol display, con su sombra y su contorno.
pub(super) fn active_row(
    spans: &str,
    size: f32,
    baseline: f32,
    x: f32,
    anchor: &str,
    style: &LineStyle<'_>,
) -> String {
    let (colors, ink) = style.colors();
    let (a, b, c) = (&colors[0], &colors[1], &colors[2]);
    let weight = weight_attr(style);
    let tracking = style.tracking;

    match style.look.style {
        // Relleno en degradado, sombra de color y contorno grueso.
        LyricStyle::Gradient => format!(
            r##"  <g transform="rotate({rotation} {x} {y})"{weight}>
    <text x="{sx}" y="{sy}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}" fill="{shadow}" opacity="0.85">{spans}</text>
    <text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}"
          fill="url(#g)" stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
          paint-order="stroke">{spans}</text>
  </g>
"##,
            sx = x + size * 0.075,
            sy = baseline + size * 0.085,
            x = x,
            y = baseline,
            anchor = anchor,
            rotation = style.rotation,
            stroke = size * 0.125 * style.stroke_scale,
            size = size,
            spans = spans,
            family = font_family(style.family),
            weight_num = style.weight,
            ink = ink,
            shadow = c,
            weight = weight,
        ),
        // Color plano: el más legible de todos.
        LyricStyle::Solid => format!(
            r##"  <g transform="rotate({rotation} {x} {y})"{weight}>
    <text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}"
          fill="{fill}" stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
          paint-order="stroke">{spans}</text>
  </g>
"##,
            x = x,
            y = baseline,
            anchor = anchor,
            rotation = style.rotation,
            stroke = size * 0.10 * style.stroke_scale,
            size = size,
            spans = spans,
            family = font_family(style.family),
            weight_num = style.weight,
            fill = b,
            ink = ink,
            weight = weight,
        ),
        // Neón: halo ancho detrás y relleno claro.
        LyricStyle::Neon => format!(
            r##"  <g transform="rotate({rotation} {x} {y})"{weight}>
    <text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}" fill="{glow}" opacity="0.55"
          stroke="{glow}" stroke-width="{halo}" stroke-linejoin="round"
          paint-order="stroke">{spans}</text>
    <text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}"
          fill="{fill}" stroke="{edge}" stroke-width="{stroke}" stroke-linejoin="round"
          paint-order="stroke">{spans}</text>
  </g>
"##,
            x = x,
            y = baseline,
            anchor = anchor,
            rotation = style.rotation,
            stroke = size * 0.035 * style.stroke_scale,
            halo = size * 0.20,
            size = size,
            spans = spans,
            family = font_family(style.family),
            weight_num = style.weight,
            fill = a,
            glow = b,
            edge = c,
            weight = weight,
        ),
        // Sombra dura desplazada, estilo imprenta.
        LyricStyle::Shadow => format!(
            r##"  <g transform="rotate({rotation} {x} {y})"{weight}>
    <text x="{sx}" y="{sy}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}" fill="{ink}">{spans}</text>
    <text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
          font-size="{size}" letter-spacing="{tracking}"
          fill="{fill}" stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
          paint-order="stroke">{spans}</text>
  </g>
"##,
            sx = x + size * 0.11,
            sy = baseline + size * 0.11,
            x = x,
            y = baseline,
            anchor = anchor,
            rotation = style.rotation,
            stroke = size * 0.055 * style.stroke_scale,
            size = size,
            spans = spans,
            family = font_family(style.family),
            weight_num = style.weight,
            fill = b,
            ink = ink,
            weight = weight,
        ),
    }
}

/// SVG de una línea partida en dos renglones.
///
/// Se usa cuando la línea es tan larga que el ajuste automático la dejaría
/// demasiado chica. Mantiene el mismo tratamiento que la versión de una fila.
pub(super) fn line_svg_wrapped(
    first: &str,
    second: &str,
    size: f32,
    variant: Variant,
    style: &LineStyle<'_>,
) -> String {
    let width = 6000.0;
    let step = size * 1.05 * style.line_height;
    let height = size * 2.1 + step;
    let (x, anchor) = style.anchor_x(width, size);
    let base1 = size * 1.45;
    let base2 = base1 + step;
    let (colors, _ink) = style.colors();
    let (a, b, c) = (&colors[0], &colors[1], &colors[2]);
    let filter = weight_filter(style, size);
    let weight = weight_attr(style);
    let tracking = style.tracking;

    match variant {
        Variant::Active => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
{filter}
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="{a}"/>
      <stop offset="50%" stop-color="{b}"/>
      <stop offset="100%" stop-color="{c}"/>
    </linearGradient>
  </defs>
{row1}{row2}</svg>"##,
            row1 = active_row(&word_spans(first, size), size, base1, x, anchor, style),
            row2 = active_row(&word_spans(second, size), size, base2, x, anchor, style),
            width = width,
            height = height,
            a = a,
            b = b,
            c = c,
            filter = filter,
        ),
        Variant::Next => {
            let fill = style.next_color.unwrap_or("#D6D6D6");
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
{filter}  <text x="{x}" y="{y1}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
        font-size="{size}" letter-spacing="{tracking}" fill="{fill}"{weight}
        stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
        paint-order="stroke">{first}</text>
  <text x="{x}" y="{y2}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight_num}"
        font-size="{size}" letter-spacing="{tracking}" fill="{fill}"{weight}
        stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
        paint-order="stroke">{second}</text>
</svg>"##,
                x = x,
                y1 = base1,
                y2 = base2,
                anchor = anchor,
                stroke = size * 0.028,
                size = size,
                first = escape_xml(first),
                second = escape_xml(second),
                width = width,
                height = height,
                family = font_family(style.family),
                weight_num = style.weight,
                fill = fill,
                ink = NEXT_INK,
                filter = filter,
                weight = weight,
            )
        }
    }
}

pub(super) fn line_svg(text: &str, size: f32, variant: Variant, style: &LineStyle<'_>) -> String {
    let escaped = escape_xml(text);
    let width = 6000.0;
    let height = size * 2.1;
    let baseline = size * 1.45;
    let center = width / 2.0;
    let (colors, _ink) = style.colors();
    let (a, b, c) = (&colors[0], &colors[1], &colors[2]);
    let filter = weight_filter(style, size);
    let tracking = style.tracking;

    match variant {
        // Rol A: el tratamiento lo decide el estilo elegido.
        Variant::Active => {
            let row = active_row(
                &word_spans(text, size),
                size,
                baseline,
                center,
                "middle",
                style,
            );
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
{filter}
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="{a}"/>
      <stop offset="50%" stop-color="{b}"/>
      <stop offset="100%" stop-color="{c}"/>
    </linearGradient>
  </defs>
{row}</svg>"##,
                width = width,
                height = height,
                a = a,
                b = b,
                c = c,
                row = row,
                filter = filter,
            )
        }
        // Rol B: misma familia, plana y atenuada, sin rotación ni degradado.
        Variant::Next => {
            let fill = style.next_color.unwrap_or("#D6D6D6");
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
{filter}  <text x="{x}" y="{y}" text-anchor="middle" font-family="{family}" font-weight="{weight_num}"
        font-size="{size}" letter-spacing="{tracking}" fill="{fill}"{weight}
        stroke="{ink}" stroke-width="{stroke}" stroke-linejoin="round"
        paint-order="stroke">{text}</text>
</svg>"##,
                x = center,
                y = baseline,
                stroke = size * 0.028,
                size = size,
                text = escaped,
                width = width,
                height = height,
                family = font_family(style.family),
                weight_num = style.weight,
                fill = fill,
                ink = NEXT_INK,
                filter = filter,
                weight = weight_attr(style),
            )
        }
    }
}

/// Trazo de pincel que subraya la línea activa.
pub(super) fn underline_svg(width: u32, height: u32) -> String {
    let w = width.max(2) as f32;
    let h = height.max(2) as f32;
    let mid = h * 0.52;
    let d = format!(
        "M 6 {mid} C {c1x} {c1y}, {c2x} {c2y}, {mx} {mid} S {c3x} {c3y}, {end} {mid}",
        c1x = w * 0.18,
        c1y = h * 0.16,
        c2x = w * 0.30,
        c2y = h * 0.92,
        mx = w * 0.48,
        c3x = w * 0.74,
        c3y = h * 0.18,
        end = w - 6.0,
    );
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
  <path d="{d}" fill="none" stroke="{magenta}" stroke-width="{stroke}"
        stroke-linecap="round" opacity="0.95"/>
  <path d="{d}" fill="none" stroke="{orange}" stroke-width="{thin}"
        stroke-linecap="round" opacity="0.42" transform="translate(0 -1)"/>
</svg>"##,
        width = width,
        height = height,
        stroke = h * 0.58,
        thin = h * 0.12,
        magenta = MAGENTA,
        orange = ORANGE,
    )
}

/// Convierte la línea en texto plano, sin rotaciones ni tamaños por palabra.
///
/// La presentación debe ser uniforme: la misma línea se lee igual en todos los
/// fotogramas y las palabras comparten baseline y cuerpo.
pub(super) fn word_spans(text: &str, _size: f32) -> String {
    text.split_whitespace()
        .map(escape_xml)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parte un mensaje en líneas de longitud aproximada para la pantalla final.
pub(super) fn wrap_end_text(text: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let next_len =
                line.chars().count() + usize::from(!line.is_empty()) + word.chars().count();
            if !line.is_empty() && next_len > max_chars {
                lines.push(line);
                line = word.to_string();
            } else {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    if lines.is_empty() && !text.trim().is_empty() {
        lines.push(text.trim().to_string());
    }
    lines
}
