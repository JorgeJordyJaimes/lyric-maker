//! Posiciones del logo fijadas a mano por el usuario.
//!
//! Son **globales por plantilla**, no por canción: si el usuario arrastró el
//! logo de una plantilla, queda movido para todo lo que use ese diseño. Viven
//! en su propio archivo, fuera del proyecto y del audio.
//!
//! Este módulo es la **única** fuente de verdad: la ventana y la CLI lo usan
//! por igual, para que la misma canción con la misma plantilla no produzca dos
//! videos distintos según la puerta por la que se exporte (NFR-08).

use std::collections::HashMap;
use std::path::PathBuf;

use kumbia_core::Template;
use serde::{Deserialize, Serialize};

/// Posición manual del logo, en coordenadas 0–1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WordmarkPos {
    pub x: f32,
    pub y: f32,
}

/// Ruta del archivo de ajustes.
///
/// Si `%APPDATA%` no existe (no debería pasar en Windows), cae a `%TEMP%`:
/// mejor un ajuste que no sobrevive a la sesión que romper el arranque. En
/// pruebas se usa una carpeta propia: **el archivo de ajustes del usuario no
/// se toca desde los tests ni por accidente**.
pub fn path() -> PathBuf {
    let base = if cfg!(test) {
        std::env::temp_dir().join("kumbia-render-tests")
    } else {
        std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
    };
    base.join("EditorVideoKumbia").join("plantillas.json")
}

/// Único candado del archivo de ajustes: serializa lecturas y escrituras
/// entre comandos (p. ej. `clear_wordmark` no debe pisar un guardado en curso).
fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Carga sin candado; el llamador lo sostiene. Un archivo corrupto se
/// preserva como `.bak` junto al original en vez de perderse en silencio:
/// la siguiente escritura no destruye la evidencia y el usuario puede
/// recuperarla renombrando.
fn load_locked() -> HashMap<String, WordmarkPos> {
    let target = path();
    match std::fs::read_to_string(&target) {
        Ok(raw) => match serde_json::from_str(&raw) {
            Ok(map) => map,
            Err(_) => {
                let mut backup = crate::atomic_write::unique_temp_path(&target).into_os_string();
                backup.push(".bak");
                let _ = std::fs::rename(&target, PathBuf::from(backup));
                HashMap::new()
            }
        },
        Err(_) => HashMap::new(),
    }
}

/// Carga todos los ajustes guardados.
pub fn load() -> HashMap<String, WordmarkPos> {
    let _guard = lock();
    load_locked()
}

/// Guarda todos los ajustes, creando la carpeta si hace falta. Escritura
/// atómica (temporal + `fsync` + rename).
pub fn save(map: &HashMap<String, WordmarkPos>) -> Result<(), std::io::Error> {
    let _guard = lock();
    save_locked(map)
}

fn save_locked(map: &HashMap<String, WordmarkPos>) -> Result<(), std::io::Error> {
    let target = path();
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let raw =
        serde_json::to_string_pretty(map).map_err(|e| std::io::Error::other(e.to_string()))?;
    crate::atomic_write::atomic_write(&target, raw.as_bytes())
}

/// Carga, modifica y guarda bajo un único candado. `change` devuelve
/// `true` si el mapa cambió y debe persistirse.
pub fn update(
    change: impl FnOnce(&mut HashMap<String, WordmarkPos>) -> bool,
) -> Result<(), std::io::Error> {
    let _guard = lock();
    let mut map = load_locked();
    if change(&mut map) {
        save_locked(&map)?;
    }
    Ok(())
}

/// Aplica al manifiesto la posición manual del logo, si el usuario la fijó.
///
/// No se valida contra solapes ni zonas seguras: es una decisión explícita del
/// usuario con la previsualización delante.
pub fn apply(template: &mut Template) {
    let Some(pos) = load().get(&template.id).copied() else {
        return;
    };
    if let Some(region) = template.regions.get_mut("wordmark") {
        region.x = pos.x;
        region.y = pos.y;
    }
    template.manual_wordmark = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guardar_y_cargar_es_ida_y_vuelta() {
        let mut map = HashMap::new();
        map.insert("LYRICS_H_DER".to_string(), WordmarkPos { x: 0.5, y: 0.25 });
        assert!(save(&map).is_ok());
        assert_eq!(
            load().get("LYRICS_H_DER").copied(),
            Some(WordmarkPos { x: 0.5, y: 0.25 })
        );

        // El ajuste manual puede salir de la zona segura: es una decisión
        // explícita del usuario y el validador debe respetarla.
        let mut template =
            crate::embedded_template("LYRICS_H_DER").expect("Gradiente debe existir");
        template.regions.get_mut("wordmark").unwrap().y = 0.90;
        assert!(
            template.validate().is_err(),
            "sin ajuste manual debe fallar"
        );
        map.insert("LYRICS_H_DER".to_string(), WordmarkPos { x: 0.5, y: 0.90 });
        save(&map).expect("debe guardar");
        apply(&mut template);
        assert!(template.manual_wordmark);
        assert!(template.validate().is_ok(), "el ajuste manual es válido");

        // Limpieza: el archivo de ajustes es del usuario, no de las pruebas.
        let _ = std::fs::remove_file(path());
    }
}
