# Rescate de Windows en esta sesión

Guarda este paquete **fuera de la carpeta de Legion Panel**, en el disco local. Conserva también una vía de vuelta que funcione sin abrir ningún programa de esa sesión, como una segunda cuenta preparada de antemano y un punto de control de la máquina virtual.

Rescate funciona sin el panel, su supervisor, el ZIP original, Node ni red. Su única acción posible es abrir el Explorer del directorio de Windows una vez y comprobar si responde. Deja intacto el próximo inicio de sesión. No elimina una directiva, desbloquea una cuenta ni cierra procesos.

Si el ensayo tiene una retirada programada, comprueba también que se ha retirado la directiva de la cuenta. Ver la barra de Windows en esta sesión no demuestra qué se abrirá en la siguiente. La medida `Laboratorio.exe reversion` se hace al volver a entrar.

## Antes del ensayo

1. Verifica el SHA-256 del ZIP y extrae la carpeta completa en una ruta que puedas localizar. El ejecutable no está firmado. Mantén activas las protecciones de Windows.
2. Con Cometa cerrado, en la sesión local desbloqueada y sin elevar permisos, consulta el código desde la carpeta de rescate en PowerShell con `(Start-Process .\Rescate.exe -ArgumentList '--comprobar' -Wait -PassThru).ExitCode`. La comprobación no muestra diálogos ni abre Explorer.
3. Comprueba que puedes acceder a la carpeta desde el Administrador de tareas incluso cuando la carpeta del panel está ausente. Si dependes de una pantalla táctil, comprueba antes cómo abrirlo sin teclado físico. Si no tienes una salida probada, conserva Explorer.

## Si falta el escritorio

1. Si responde el panel usa **Volver a Windows**. Si responde el supervisor usa **Ctrl + Mayús + F11**. Espera a que termine el cierre.
2. Si faltan ambos, abre el [Administrador de tareas](https://support.microsoft.com/es-es/accessibility/windows/keyboard-shortcuts-in-windows) con **Ctrl + Mayús + Esc** o desde **Ctrl + Alt + Supr**. Elige **Ejecutar nueva tarea**, busca `Rescate.exe` en la carpeta independiente y ábrelo sin marcar la opción de administrador.
3. Solo si faltan el escritorio y la barra verás la pregunta para abrir Explorer. **Cancelar** es la opción inicial. Al aceptar se repiten las comprobaciones. Si ya hay una parte de Explorer o del panel, el rescate se detiene.
4. Comprueba Inicio, la barra y una carpeta. Si la recuperación es parcial o falla, usa la cuenta de recuperación o el punto de control. Evita repetir el lanzamiento. Anota cualquier intervención manual como fallo de la recuperación automática.

| Código | Significado |
|---|---|
| 0 | Responden el escritorio y la barra de Windows |
| 10 | Sesión no interactiva, bloqueada, elevada o excluida |
| 11 | Aún hay una ventana del panel, Inicio o la barra propia |
| 12 | Faltan las dos ventanas de Windows durante la comprobación |
| 13 | Estado parcial, cambiante o sin verificar |
| 17 | Confirmación cancelada |
| 64 | Argumentos no reconocidos |
