# Bandeja sin Explorer · 0.13.1

Esta herramienta portátil comprueba si otra aplicación puede enviar iconos a una bandeja propia en Windows 11 x64. La bandeja de prueba vive en un escritorio Win32 temporal sin Explorer. El escritorio habitual sigue visible con Explorer en marcha. No se configura el inicio de sesión, no se instala nada y no se necesita Hyper-V.

![Dos iconos recibidos por la bandeja de prueba en Windows 11, tras actualizar el primero y mostrar el segundo](https://raw.githubusercontent.com/josete734/legion-panel/v0.13.1/assets/tray-windows.png)

Vista generada con `Bandeja.exe ver --vista` en la Legion Go con Windows 11, compilación 26300. Los dos iconos proceden de un emisor de prueba independiente. El receptor aceptó siete operaciones, rechazó cero y recibió confirmación de una selección. Explorer siguió respondiendo en el escritorio habitual.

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
