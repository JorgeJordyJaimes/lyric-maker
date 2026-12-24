# Convenciones de trabajo

Este archivo lo leen los agentes que trabajan en el repositorio. Si algo acá contradice una instrucción puntual del usuario, gana el usuario.

## Frases del usuario

| Frase | Significado |
|---|---|
| **"actualiza el proyecto"** | Traer los cambios que el usuario hizo desde **otra máquina**: `git fetch` y luego integrar `origin/main`. **No** significa actualizar dependencias. |
| "actualiza las dependencias" | `cargo update` y verificar que todo siga compilando y en verde. |
| **"sube la versión"** | Subir la app a la versión indicada, listar los cambios desde la última versión y publicar la release con su tag. |

## Reglas del proyecto

1. **Nunca escribir en los archivos de audio del usuario sin confirmación explícita.** El módulo `kumbia-tags` es el único autorizado, y debe respaldar antes de escribir.
2. **Las decisiones de presentación no contaminan el archivo.** El LRC dice qué se canta y cuándo; el render decide qué se dibuja en los silencios. Nunca insertar `♪` en la letra.
3. **Cada dato aparece una sola vez por cuadro.**
4. **Renderizar siempre con `--release`.** En debug, `resvg` y `tiny-skia` son cien veces más lentos y parece que el motor está roto.
5. **`fixtures/` no se versiona.** Son medios del usuario.
6. **Siempre hacer push al terminar.** Cada corrección o ronda de cambios se cierra con commit **y** `git push origin main`; no dejar commits locales sin publicar.
7. **La versión se sube solo cuando el usuario lo pide.** Al subirla: actualiza todas las versiones (workspace, app, `tauri.conf.json` y locks), escribe los cambios desde la última versión en `RELEASE_NOTES.md` (se publica en la release y la muestra el actualizador), publícalos en la respuesta y crea y empuja el tag `vX.Y.Z` para disparar el actualizador.

## Comandos

```powershell
./scripts/check.ps1      # fmt + clippy + tests Rust/app/frontend + build
./scripts/dev.ps1        # levanta la app con recarga del frontend

cargo run -p kumbia-cli -- lyrics "fixtures/cancion.mp3"
cargo run --release -p kumbia-cli -- render "fixtures/cancion.mp3" --from 26 --seconds 8
```

## Niveles de cambio

No todo cambio merece el mismo proceso:

| Nivel | Qué incluye | Qué exige |
|---|---|---|
| **Trivial** | Copy, CSS, un `disabled`, un typo, un ajuste sin cambio de comportamiento. | `./scripts/check.ps1` y push. Sin spec ni plan. |
| **Comportamiento** | Cambia lo que el usuario ve o cómo se guarda/renderiza. | Diseño corto, pruebas, documento dueño, cronología y push. |
| **Arquitectura** | Modelo de datos, contrato de plantilla, motor o refactor grande. | Spec y plan en `docs/superpowers/`, revisión final, documentos dueños y push. |

Si dudás del nivel, elegí el mayor. La documentación de comportamiento se actualiza en **un** documento dueño; no se copia el contrato a otros.

## Documentación

- El índice es **`docs/README.md`**. Cada documento trata **un tema**; no agregues un archivo que mezcle producto, contrato e historial.
- Los contratos tienen **un único dueño**: requerimientos en `docs/especificacion/10` y `11`, LRC en `12`, modelo de datos en `13`, plantilla en `14`, estilo en `docs/identidad/30`.
- **No dupliques un contrato** para «tenerlo a mano»: cítalo por ruta o por ID (`RF-*`, `NFR-*`, `D-P*`, `D-T*`).
- **No actualices documentación salvo que el usuario lo pida explícitamente.** Si no lo pide, el código y las pruebas son el único cierre.
- Cuando el usuario pida actualizar documentación: actualiza el documento dueño **y** `docs/historial/52-cronologia.md`; si es una corrección con causa, añádela a `docs/historial/51-decisiones-tecnicas.md` con «antes / ahora / por qué».
- `AUDITORIA.md` es la **puerta** para un auditor, no el contenido: si crece, algo se está duplicando.

## Idioma

- Documentación, comentarios y mensajes al usuario: **español**.
- Identificadores de código: **inglés**.

## Antes de dar algo por terminado

- `cargo fmt --all --check`, `clippy -D warnings` y `cargo test --workspace` en verde.
- Si tocaste el render, mirá un fotograma real, no solo el resultado de las pruebas.
- La rama queda limpia y sincronizada con `origin/main` (`git push origin main`).
