# Ensayo de recuperación de Legion Panel

Usa este paquete solo en el **invitado desechable de Hyper-V** con Windows 11 Pro x64, una cuenta de ensayo y una segunda cuenta de rescate con Explorer. Comprueba antes que la segunda cuenta tiene acceso independiente y que puedes volver a un [punto de control](https://learn.microsoft.com/en-us/windows-server/virtualization/hyper-v/checkpoints). Deja el anfitrión con su escritorio habitual. Mantén Cometa cerrada durante todas las pruebas.

## Preparación

1. Comprueba los SHA-256 externos de los dos ZIP de la misma versión. Extráelos por separado en rutas locales cortas. Comprueba los ficheros de cada manifiesto y ejecuta la verificación del paquete del panel. Si algo falla, detén el ensayo.
2. En la copia del invitado, coloca solo `Laboratorio.exe` junto a `Escritorio.exe` y `legion-panel.exe`. Usa una carpeta nueva en el disco del invitado, sin sincronización ni unidades compartidas. Los ejecutables carecen de firma. Mantén activas las protecciones de Windows.
3. En cada fase, abre una consola sin elevar permisos dentro de la sesión de ensayo. Si falta Explorer, usa el Administrador de tareas para abrir PowerShell. Deja la consola en una ventana normal. Cierra el menú del panel, muestra la barra y espera a que se estabilicen las ventanas. Ejecuta solo la medida que corresponda.

| Momento | Medida en PowerShell | Señales que deben coincidir en las dos muestras |
|---|---|---|
| Antes del ensayo | `.\Laboratorio.exe base` | Explorer responde, sin ventanas del panel ni sustitución configurada. |
| Opcional, con el escritorio normal antes del ensayo o después de la reversión | `.\Laboratorio.exe bandeja` | Igual que la base y al menos un botón compatible de la bandeja. La lista debe permanecer estable. |
| Tras iniciar sesión con la interfaz de prueba | `.\Laboratorio.exe panel` | La directiva señala a este supervisor. Faltan las dos ventanas de Explorer. El panel responde con Inicio y barra visibles y un supervisor identificado. |
| Tras salir o recuperar el control | `.\Laboratorio.exe vuelta` | Explorer responde, sin ventanas del panel. La cuenta conserva la directiva de prueba para su siguiente inicio. |
| Tras retirar la directiva e iniciar sesión de nuevo | `.\Laboratorio.exe reversion` | Estado normal como en la primera medida. Repetir tras reiniciar la máquina virtual. |

Añade `--guardar` al final para crear un informe junto a la herramienta, con nombre exclusivo. Guarda fase, fecha numérica UTC, versiones y estados. Omite nombres de usuario, rutas, identificadores, títulos y valores literales del registro. El informe es texto local editable. Sin la opción de guardado, solo aparece el resultado en consola.

### Compatibilidad de la bandeja

Para la medida opcional, sal del panel, deja visible la barra principal de Windows y cierra sus desplegables. La herramienta lee dos veces los botones que admite el panel. Compara identidad, nombre y orden en memoria. Solo informa de cuántos corresponden a aplicaciones, al desplegable, a ajustes rápidos y a notificaciones. No pulsa los botones ni guarda sus nombres. Un cambio de etiqueta puede producir una discrepancia incluso con el mismo recuento.

Un resultado favorable con cero botones de aplicaciones demuestra solo el acceso a controles del sistema. Con el panel abierto aparte, comprueba que la lista corresponde a lo visible y que una aplicación de prueba acepta la orden. Repite con la aplicación cerrada entre la lectura y la selección. La segunda pulsación debe rechazarse. Las otras cuatro medidas son independientes de esta prueba.

## Interpretación

Lee `$LASTEXITCODE` inmediatamente después. **0** indica que las dos muestras, separadas por un segundo, coinciden con la fase. **1** indica cambio o discrepancia. **10** señala una sesión no disponible, elevada o excluida. **11** indica que el invitado no cumple la comprobación de entorno. **64** indica argumentos incorrectos. **74** indica un problema de registro del informe.

La herramienta consulta el modelo de máquina virtual de Microsoft, la edición Pro y la compilación, que debe ser al menos 22000. Estos datos orientan sobre el entorno. Verifica por separado que estás en la máquina virtual correcta. La comprobación de [interfaz personalizada](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-winlogon#customshell) admite la ruta absoluta de este `Escritorio.exe` con o sin comillas, sin argumentos. Comprueba también el valor normal de Winlogon del equipo y la ausencia de otras sustituciones. Confirma el alcance con [gpresult](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/gpresult) en ambas cuentas. El laboratorio no configura la directiva, inicia programas, modifica el registro ni ejecuta la recuperación.

## Qué comprobar a mano

- Al inicio, abre Inicio, cambia de aplicación, maximiza una ventana y abre una carpeta. En la cuenta de rescate debe seguir apareciendo Explorer.
- Sin Explorer, abre la bandeja desde la barra de ensayo. Verifica los controles locales disponibles en la máquina virtual, el aviso de «Iconos de Windows» y la vuelta a Ajustes. Red, Bluetooth y batería pueden no estar disponibles en el invitado.
- Ensaya por separado la salida normal, Ctrl + Mayús + F11, caída del panel, cuelgue, pérdida del supervisor, ejecutable ausente y bloqueo y desbloqueo. Registra el tiempo hasta recuperar el control y cualquier ayuda necesaria.
- Después de cada fallo, comprueba Inicio, la barra y una carpeta de Windows. Si el paquete es inaccesible, prueba la reversión desde la cuenta de rescate sin depender de sus ejecutables.
- Verifica la reversión en dos inicios de sesión, incluido uno tras reiniciar el invitado. Si hace falta restaurar el punto de control, registra ese caso como fallido.

Una medida favorable no acredita que el escritorio sea utilizable, que el atajo funcione o que la directiva se haya retirado de forma permanente. Ningún código de salida autoriza cambiar el escritorio del anfitrión.
