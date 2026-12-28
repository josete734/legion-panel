# Bandeja sin Explorer · 0.18.0

Esta herramienta portátil comprueba si otra aplicación puede enviar iconos a una bandeja propia en Windows 11 x64. La bandeja de prueba vive en un escritorio Win32 temporal sin Explorer. El escritorio habitual sigue visible con Explorer en marcha. No se configura el inicio de sesión, no se instala nada y no se necesita Hyper-V.

## Qué hace la bandeja del panel

- Con Explorer activo se leen los botones visibles de su área de notificación. X actualiza y conserva el foco solo si coincide la identidad completa. Un icono que ofrece únicamente un desplegable propio aparece con **Menú**. A lo abre mediante [Expand](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationexpandcollapsepattern-expand). Se evita [ShowContextMenu](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationelement3-showcontextmenu) porque puede actuar sobre un elemento superior. Win + B permite ir directamente a la bandeja de Windows.
- Si cambia o caduca un botón, el panel vuelve a leer los iconos una vez. No repite la acción. Comprueba qué ha ocurrido en la aplicación antes de intentarlo otra vez. El icono propio renegocia la versión 4 al registrarse y descarta los avisos pendientes de la inscripción anterior.
- En el modo experimental sin Explorer, puedes volver a ventanas del mismo proceso y, en iconos compatibles, solicitar la activación o el menú de la aplicación. «Volver» es la selección inicial. Si se oculta, cambia o vuelve a registrarse un icono, selecciónalo otra vez.

La prueba nativa de desarrollo añade dos ventanas ocultas, identificadores coincidentes, negociación de versiones 3 y 4 y una segunda bandeja temporal. Las catorce operaciones de ese caso se ejecutan en un escritorio no interactivo. El visor descrito a continuación mantiene su secuencia independiente de siete operaciones.

![Dos iconos recibidos por la bandeja de prueba en Windows 11, tras actualizar el primero y mostrar el segundo](https://raw.githubusercontent.com/josete734/legion-panel/v0.13.1/assets/tray-windows.png)

Imagen histórica de la versión 0.13.1 generada con `Bandeja.exe ver --vista` en la Legion Go con Windows 11, compilación 26300. Los dos iconos proceden de un emisor de prueba independiente. El receptor aceptó siete operaciones, rechazó cero y recibió confirmación de una selección. Explorer siguió respondiendo en el escritorio habitual.

## Prueba visual

1. Deja Cometa cerrada. Usa una sesión local desbloqueada con Explorer, sin elevar permisos. No hace falta abrir Legion Panel.
2. Comprueba el SHA-256 del ZIP contra el archivo `.zip.sha256`. Extráelo en una carpeta nueva y contrasta sus archivos con `SHA256SUMS.txt`. El ejecutable carece de firma. Mantén activas las protecciones de Windows.
3. En PowerShell, dentro de esa carpeta, ejecuta la prueba. Lee el código de salida justo después.

```powershell
.\Bandeja.exe ver
$LASTEXITCODE
```

La ventana de seguimiento muestra lo que recibe el escritorio temporal. El total incluye los iconos visibles, los ocultos y los que aún no tienen imagen. Un registro oculto que tampoco tiene imagen solo cuenta como oculto. El visor no dibuja los iconos ocultos. En el paso 3 hay dos registros y se ve un único icono. En el paso 4 se ven los dos. El segundo proceso usa la [API de iconos de Windows](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw). El primer icono se identifica por ventana y número. El segundo usa un GUID. Los dibujos reales son iconos del sistema y pueden diferir de los de la simulación.

| Operación | Resultado esperado |
|---|---|
| Añadir el primero y negociar la versión 4 | Un icono visible |
| Añadir el segundo oculto | Sigue visible solo el primero |
| Mostrar el segundo | Dos iconos, sin reenviar la imagen del segundo |
| Actualizar el primero | La imagen cambia y el emisor recibe una única selección de prueba |
| Borrar por GUID y después por número | Queda uno y luego ninguno |

El seguimiento se cierra al terminar. Esc o la X lo interrumpen. La comprobación normal exige siete operaciones aceptadas, una respuesta validada, salida del emisor y la misma barra y escritorio de Explorer antes, durante y después. Si algo falla, conserva el código y los recuentos. Evita repetir el ensayo hasta identificar qué ocurrió. No cierres Explorer.

## Otras modalidades

- `.\Bandeja.exe comprobar` ejecuta la misma secuencia sin visor ni pausas de presentación.
- `.\Bandeja.exe simular` procesa siete mensajes ficticios en memoria. Sirve para comprobar el análisis de datos y el dibujo sin recurrir al sistema de ventanas. No acredita compatibilidad nativa.
- Añade `--vista` a cualquiera de las tres pruebas anteriores para guardar una imagen BMP de los dos iconos propios, tomada del dibujo en memoria antes de retirarlos. El archivo se crea en la carpeta actual solo tras completar la prueba, sin sobrescribir uno existente. No se captura la pantalla.
- `.\Bandeja.exe observar` abre durante 30 segundos un visor pasivo para clientes de prueba independientes. El nombre temporal que muestra la consola identifica el escritorio del receptor. El cliente debe iniciar su propia instancia en ese escritorio mediante [STARTUPINFO.lpDesktop](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/ns-processthreadsapi-startupinfow) y salir por sí mismo. Usa solo clientes propios y de confianza diseñados para esta prueba. Sin un cliente aparecerá vacío. No se traen aplicaciones de la sesión habitual, se descartan sus textos y no se envían acciones, se guardan imágenes ni se abren menús. El visor admite hasta 64 registros. Si el cliente externo sigue en marcha, puede mantener vivo ese escritorio después de cerrar el receptor.

| Código | Significado |
|---|---|
| 0 | Secuencia completa para la modalidad solicitada. En observación indica al menos una imagen visible y ningún mensaje de iconos rechazado por el analizador |
| 1 | Secuencia incompleta, cancelación, falta de iconos o incompatibilidad |
| 10 | Sesión bloqueada, elevada o excluida |
| 11 | Se requiere Windows con Explorer verificado en el escritorio habitual |
| 12 | No se pudo confirmar el aislamiento, la respuesta del escritorio original o el cierre |
| 64 | Argumentos no reconocidos |
| 74 | No se pudo guardar la vista, por ejemplo si ya existe |

## Alcance

Windows limita los [mensajes de ventanas al mismo escritorio](https://learn.microsoft.com/en-us/windows/win32/winstation/desktops). Esta separación no protege frente a programas maliciosos. Los permisos de los clientes siguen siendo los de la cuenta. El receptor comprueba el nombre del escritorio y que [no recibe la entrada del usuario](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getuserobjectinformationw). No pide cambiar de escritorio ni anuncia una barra nueva al resto del sistema.

El receptor y el emisor usan [EnumDesktopWindows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdesktopwindows) para comprobar que la otra ventana está en el mismo escritorio temporal. Verifican también el proceso y el hilo. La prueba se interrumpe si no pueden confirmar el aislamiento.

El transporte interno de la bandeja puede variar entre compilaciones de Windows. La prueba se limita al formato observado en la compilación 26300. Los iconos monocromos que invierten el fondo se aproximan sobre negro. Se omiten avisos emergentes, el menú contextual y la ubicación del icono. La prueba no acredita el arranque de una cuenta sin Explorer ni la recuperación de un escritorio tras un fallo.

## Receptor integrado en el escritorio de la 0.18.0

El panel normal y el ensayo con Explorer conservan la bandeja de Windows. El receptor del escritorio alternativo solo se inicia si la configuración de la cuenta señala exactamente al supervisor del paquete, en Windows 11 Pro x64, en una sesión local disponible, con supervisor activo y sin las dos ventanas del shell de Windows. No basta con cerrar Explorer. El [diagnóstico](https://github.com/josete734/legion-panel/blob/v0.14.1/LABORATORIO.md) no realiza esa configuración.

El receptor tiene su propio hilo y avisa mediante [TaskbarCreated](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar) cuando adquiere la bandeja vacía. Admite hasta 64 registros, incluidos emisores con una [ventana solo de mensajes](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#message-only-windows). Mantiene el dibujo, la identidad y, si es compatible, el número de mensaje privado. No usa rutas ni reproduce texto del cliente. El identificador de ventana de un mensaje recibido no autentica al emisor.

Al elegir una acción se comprueban de nuevo el registro, la visibilidad, la ventana, el hilo, el proceso y su tiempo de creación. Solo el gesto del usuario permite enviar el evento al cliente. Se admite el rango de mensajes privados de aplicación de 0x8000 a 0xbfff. Se respeta el [formato de cada versión](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw). Que Windows acepte el mensaje no garantiza que aparezca el menú.

Los avisos clásicos con NIF_INFO se reducen a un indicador. Solo queda pendiente el último, durante tres segundos como máximo. Inicio puede mostrar el nombre de la aplicación sin robar el foco. No hay historial, cuerpo del mensaje ni acciones de notificación. El visor pasivo de laboratorio sigue descartando los mensajes de acción.

Una prueba nativa de la 0.14.1 ejercita este mismo receptor de mensajes en otro escritorio temporal, dentro de la sesión no interactiva de pruebas. Un segundo proceso usa la API pública de Windows para añadir, ocultar, mostrar con otra imagen, quitar, volver a añadir y quitar un icono. Comprueba que el nuevo registro no hereda la selección anterior y añade y retira otro icono desde una ventana solo de mensajes. En total, ocho operaciones de Windows. Otra prueba mantiene la interfaz bloqueada y confirma que la señal independiente del supervisor libera la bandeja antes de que salga el proceso. Este caso está separado del ensayo visual de siete operaciones de `Bandeja.exe` y del arranque real de una cuenta sin Explorer.
