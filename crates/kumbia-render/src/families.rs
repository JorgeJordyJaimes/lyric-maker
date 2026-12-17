//! Familias de plantillas: identidad y fuentes con un único dueño.
//!
//! Cada familia vive en `templates/familias/<id>.json`, embebido en el
//! binario igual que los manifiestos. La ventana consume esta declaración vía
//! `list_families` y ya no mantiene familias escritas en su código (ver
//! `docs/especificacion/14-contrato-de-plantilla.md`).

use serde::{Deserialize, Serialize};

/// Esquema actual del archivo de familia.
pub const FAMILY_SCHEMA: u32 = 1;

/// Identidad y fuentes de una familia de plantillas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilySpec {
    pub schema: u32,
    pub id: String,
    pub label: String,
    pub desc: String,
    pub font_note: String,
    /// Fuentes permitidas; vacío = catálogo completo.
    #[serde(default)]
    pub fonts: Vec<String>,
}

const LYRICS: &str = include_str!("../../../templates/familias/lyrics.json");
const EDITORIAL: &str = include_str!("../../../templates/familias/editorial.json");
const DISCOGRAFIA: &str = include_str!("../../../templates/familias/discografia.json");

/// Las tres familias embebidas, en orden de aparición del selector.
///
/// Los archivos viajan en el binario: un JSON corrupto es un defecto de build,
/// no un estado de ejecución, y se reporta con `panic` antes de abrir ventana.
pub fn family_specs() -> Vec<FamilySpec> {
    let specs: Vec<FamilySpec> = [LYRICS, EDITORIAL, DISCOGRAFIA]
        .iter()
        .map(|raw| {
            let spec: FamilySpec =
                serde_json::from_str(raw).expect("archivo de familia embebido válido");
            assert_eq!(
                spec.schema, FAMILY_SCHEMA,
                "familia {}: esquema futuro",
                spec.id
            );
            assert!(!spec.label.is_empty(), "familia {}: rótulo vacío", spec.id);
            assert!(
                !spec.desc.is_empty(),
                "familia {}: descripción vacía",
                spec.id
            );
            assert!(
                !spec.font_note.is_empty(),
                "familia {}: nota de fuente vacía",
                spec.id
            );
            spec
        })
        .collect();
    let mut ids: Vec<&str> = specs.iter().map(|s| s.id.as_str()).collect();
    ids.sort_unstable();
    let unique = ids.iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), unique.len(), "ids de familia duplicados");
    specs
}

/// Resuelve una familia por su identificador; `None` si no existe.
pub fn family_by_id(id: &str) -> Option<FamilySpec> {
    family_specs().into_iter().find(|f| f.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lyrics() -> FamilySpec {
        family_by_id("lyrics").expect("la familia lyrics existe")
    }
    fn editorial() -> FamilySpec {
        family_by_id("editorial").expect("la familia editorial existe")
    }
    fn discografia() -> FamilySpec {
        family_by_id("discografia").expect("la familia discografia existe")
    }

    #[test]
    fn las_tres_familias_embebidas_cargan() {
        let specs = family_specs();
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].id, "lyrics");
        assert_eq!(specs[1].id, "editorial");
        assert_eq!(specs[2].id, "discografia");
        assert!(family_by_id("chicha").is_none());
    }

    #[test]
    fn lyrics_restringe_sus_fuentes() {
        let l = lyrics();
        assert_eq!(l.fonts, vec!["sora", "manrope", "space_grotesk", "dmsans"]);
    }

    #[test]
    fn editorial_restringe_sus_fuentes() {
        let e = editorial();
        assert_eq!(
            e.fonts,
            vec!["montserrat", "archivo_black", "sora", "league_spartan"]
        );
    }

    #[test]
    fn discografia_reutiliza_los_colores_de_editorial() {
        let d = discografia();
        assert_eq!(d.label, "Discografía");
        assert_eq!(
            d.fonts,
            vec![
                "montserrat",
                "system:Helvetica Neue",
                "inter",
                "roboto",
                "source_sans_3",
                "manrope"
            ]
        );
    }

    #[test]
    fn toda_familia_tiene_identidad_no_vacia() {
        for f in family_specs() {
            assert_eq!(f.schema, FAMILY_SCHEMA, "familia {}: esquema", f.id);
            assert!(!f.label.is_empty(), "familia {}: rótulo", f.id);
            assert!(!f.desc.is_empty(), "familia {}: descripción", f.id);
            assert!(!f.font_note.is_empty(), "familia {}: nota de fuente", f.id);
        }
    }

    #[test]
    fn family_by_id_resuelve_y_rechaza() {
        assert!(family_by_id("lyrics").is_some());
        assert!(family_by_id("inventada").is_none());
    }
}
