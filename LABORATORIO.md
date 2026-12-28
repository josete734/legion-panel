# Comprobar el escritorio en Windows 11 Pro x64

`Laboratorio.exe` lee el estado del equipo y de la sesión. Va junto a `Escritorio.exe` y `legion-panel.exe` en el ZIP principal. Funciona en un equipo físico, sin Hyper-V. No ejecuta el panel, no cambia el inicio de sesión y no instala servicios. El resultado nunca autoriza automáticamente una sustitución.

## Comprobación habitual con Explorer

1. Cierra Cometa, incluso en modo de demostración. Verifica la suma del ZIP y extrae el paquete completo en una carpeta local nueva. Los programas no están firmados. Mantén activas las protecciones de Windows.
2. En PowerShell, desde la carpeta extraída, comprueba el manifiesto. Continúa con la medida de equipo solo si la primera comprobación devuelve 0.

```powershell
.\Laboratorio.exe verificar
$LASTEXITCODE
```

**Verificar** compara el SHA-256 de los once archivos previstos con `SHA256SUMS.txt`. Falla si hay entradas repetidas, desconocidas o ausentes en el manifiesto o si cambia un archivo. Omite otros archivos de la carpeta, como tus informes. No acredita la procedencia del ZIP. Funciona incluso si el equipo bloquea los scripts de PowerShell.

```powershell
.\Laboratorio.exe equipo
$LASTEXITCODE
```

La medida **equipo** solo lee la arquitectura, la edición, la compilación y la configuración de la cuenta que la ejecuta. Puedes usar `verificar` y `equipo` por SSH con la pantalla bloqueada. Devuelve 0 si identifica Windows 11 Pro x64 y la configuración predeterminada de Explorer. No observa el escritorio interactivo, no acepta `--guardar` y no comprueba el acceso de emergencia.

3. Para el resto de medidas usa una sesión local desbloqueada sin elevar permisos. Deja una ventana normal de PowerShell abierta, sin maximizar. Comprueba cada fila solo en el momento indicado.

| Momento | Medida | Qué debe observar |
|---|---|---|
| Antes de abrir el panel | `.\Laboratorio.exe base` | Explorer responde, sin ventanas del panel ni sustitución configurada. |
| Antes de abrir el panel, con los desplegables cerrados | `.\Laboratorio.exe bandeja` | Lo anterior y al menos un botón compatible estable. |
| Abre `Escritorio.exe`. Si solo ves la barra o hay un menú abierto, pulsa Ctrl + Mayús + F9 para mostrar Inicio. Mantén visibles Inicio y la barra durante las dos lecturas | `.\Laboratorio.exe ensayo` | Explorer sigue respondiendo. El panel, Inicio y la barra pertenecen al mismo proceso supervisado. |
| Tras elegir «Salir o apagar» y «Salir del escritorio» | `.\Laboratorio.exe base` | Explorer responde y ya no hay ventanas del panel. |
| Repite el ensayo y sal con Ctrl + Mayús + F11 | `.\Laboratorio.exe base` | El mismo resultado. Prueba también Inicio y una carpeta de Windows. |

Durante el ensayo, **Ajustes → Estado del escritorio** contrasta dos muestras del sistema. Pulsa Actualizar o F5 para repetir la consulta. Cada resultado confirmado muestra el número de lectura y la hora. Una consulta fallida oculta la hora anterior. Esta vista comprueba si el proceso supervisor sigue vivo. Para comprobar la propia salida de emergencia hay que utilizar el atajo.

En la medida de bandeja se comparan la identidad, el nombre y el orden de los botones en memoria. Solo se imprimen recuentos. Un resultado sin botones de aplicaciones demuestra acceso a controles de Windows. Para probar una aplicación hace falta activarla por separado. La prueba de recepción independiente se explica en [Bandeja](https://github.com/josete734/legion-panel/blob/v0.14.1/BANDEJA.md).

## Cómo interpretar las medidas

Salvo `verificar` y `equipo`, se toman dos muestras con un segundo de separación. Añade `--guardar` para crear un informe de texto junto a la herramienta sin sobrescribir otro archivo. Contiene fase, fecha numérica UTC, versión, compilación y estados. Omite nombres de cuenta, rutas, identificadores, títulos de ventanas y contenido del registro. Es un informe local editable.

| Código | Resultado |
|---|---|
| 0 | Coincide con la fase solicitada |
| 1 | Paquete sin verificar, configuración distinta, señal ausente o muestras diferentes |
| 10 | Sesión no disponible, elevada o excluida |
| 11 | No se pudo confirmar Windows 11 Pro x64, compilación 22000 o posterior |
| 64 | Argumentos incorrectos |
| 74 | No se pudo completar el informe. Descarta cualquier archivo parcial. |

## Validación pendiente antes de sustituir Explorer

El ZIP independiente de Rescate permite comprobar y recuperar Explorer en la sesión actual aunque falte la carpeta del panel. Guárdalo por separado y ensaya su acceso desde el Administrador de tareas. Para el siguiente inicio necesitas también una vía independiente para retirar la directiva.

**Usa preferentemente una cuenta de prueba o una máquina virtual.** Para un ensayo temporal en una cuenta existente, guarda el trabajo, conecta la alimentación, comprueba el rescate fuera del paquete y ensaya la retirada automática de la directiva con un valor de prueba. Verifica una segunda vía de acceso. El usuario debe estar presente y cerrar e iniciar sesión personalmente. Bloquear y desbloquear no inicia un escritorio nuevo.

Al caducar el ensayo verifica la ausencia de la directiva. Si el panel sigue abierto, sal con Ctrl + Mayús + F11. Si el escritorio queda vacío, sigue RESCATE.md. La caducidad protege el próximo inicio y por sí sola no abre Explorer en una sesión bloqueada o averiada. Si el equipo se suspende, comprueba el resultado al reanudarlo.

Windows Pro admite una [interfaz personalizada por usuario](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell). [Shell Launcher](https://learn.microsoft.com/en-us/windows/configuration/shell-launcher/) requiere otras ediciones. El diagnóstico solo reconoce la ruta absoluta de este `Escritorio.exe`, con o sin comillas, sin parámetros. Requiere el valor normal de Winlogon del equipo y la ausencia de otras sustituciones. Nunca ejecuta lo que lee del registro.

Las medidas siguientes se aplican a una cuenta preparada. Laboratorio no configura esa cuenta ni modifica el inicio.

| Momento | Medida | Evidencia necesaria |
|---|---|---|
| Inicio de sesión alternativo | `.\Laboratorio.exe panel` | La directiva señala a este paquete. Explorer está ausente. Responden el panel, Inicio, la barra y el receptor propio de iconos, con supervisor verificado. |
| Tras volver a Windows durante esa sesión | `.\Laboratorio.exe vuelta` | Explorer responde, sin ventanas del panel. Sigue seleccionada la interfaz alternativa para el siguiente inicio. |
| Después de retirar la directiva y volver a iniciar sesión | `.\Laboratorio.exe reversion` | Estado normal como en la base. Repetir tras reiniciar. |

Ensaya por separado la salida normal, el atajo, el cierre inesperado del panel, el bloqueo de la interfaz, la pérdida de Inicio, la desaparición de la barra y sus botones, la pérdida del supervisor, la carpeta ausente y el bloqueo y desbloqueo de la sesión. Prueba también el plegado, el teclado táctil, la pantalla completa y la reanudación. El supervisor exige tres observaciones estables y distingue la cubierta de fondo de los botones de la barra. El código 16 indica que Windows respondió tras un fallo del panel. Anótalo como incidente.

Comprueba en cada vuelta que Inicio, la barra y una carpeta de Windows funcionan. Registra el tiempo, los fallos y cualquier intervención manual. Verifica la reversión en dos inicios de sesión, incluido uno tras reiniciar. Si necesitas la vía de rescate, anota que la recuperación automática falló.
