//! Análisis de la forma de onda para la barra de progreso.
//!
//! Se decodifica el audio a una tasa muy baja —solo interesa la envolvente— con
//! FFmpeg y se reduce a un pico por columna de píxel. Es un proceso externo, pero
//! ocurre **una vez por render**, no por fotograma.

use std::path::Path;
use std::process::Command;

use crate::RenderError;

/// Cantidad de muestras por segundo que se piden a FFmpeg.
const SAMPLE_RATE: u32 = 200;

/// Devuelve `buckets` valores entre 0 y 1 con la energía de cada tramo.
pub fn analyze(path: &Path, buckets: usize) -> Result<Vec<f32>, RenderError> {
    if buckets == 0 {
        return Ok(Vec::new());
    }

    let input = path.display().to_string();
    let sample_rate = SAMPLE_RATE.to_string();
    let mut command = Command::new(crate::ffmpeg_binary());
    command.args([
        "-v",
        "error",
        "-i",
        &input,
        "-ac",
        "1",
        "-ar",
        &sample_rate,
        "-f",
        "f32le",
        "-",
    ]);
    crate::hide_console_window(&mut command);
    let output = command.output().map_err(|_| RenderError::FfmpegMissing)?;

    if !output.status.success() {
        return Err(RenderError::FfmpegFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    let samples: Vec<f32> = output
        .stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();

    if samples.is_empty() {
        return Ok(Vec::new());
    }

    Ok(bucket_rms(&samples, buckets))
}

/// Agrupa las muestras en `buckets` columnas exactas (o menos si hay menos muestras)
/// usando RMS y normalizando contra el pico global.
fn bucket_rms(samples: &[f32], buckets: usize) -> Vec<f32> {
    if samples.is_empty() || buckets == 0 {
        return Vec::new();
    }

    let len = samples.len();
    let count = buckets.min(len);
    let mut peaks = Vec::with_capacity(count);

    for i in 0..count {
        let start = i * len / count;
        let end = ((i + 1) * len / count).max(start + 1).min(len);
        let chunk = &samples[start..end];
        let sum: f32 = chunk.iter().map(|s| s * s).sum();
        peaks.push((sum / chunk.len() as f32).sqrt());
    }

    // Normalizar contra el pico global para que la onda llene la barra.
    let max = peaks.iter().cloned().fold(0.0f32, f32::max);
    if max > 0.0 {
        for p in &mut peaks {
            *p = (*p / max).clamp(0.0, 1.0);
        }
    }

    peaks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_columnas_no_hay_onda() {
        assert!(analyze(Path::new("no-existe.mp3"), 0).unwrap().is_empty());
    }

    #[test]
    fn produce_la_cantidad_exacta_de_columnas() {
        let samples: Vec<f32> = (0..441).map(|i| (i as f32 / 441.0).sin()).collect();
        let peaks = bucket_rms(&samples, 220);
        assert_eq!(peaks.len(), 220);
        assert!(peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    }
}
