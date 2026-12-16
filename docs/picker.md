# File Studio Picker

Supported integration: explicit caller starts file-studio-desktop.exe with --picker MODE INITIAL_DIR RESULT_FILE [--multiple] [--ext txt] [--name Draft.txt]. Modes: open, save, folder, path. Exit 0 produces versioned UTF-8 JSON at a previously nonexistent result path; 1 means cancelled; other codes are failures. The caller owns the result directory and must validate returned paths again when opening/writing. Save returns a target without creating or writing it. Existing target requires confirmation. No registry modifications, COM replacement, injection or system-wide interception. Windows IFileDialog / WinRT pickers remain system-owned for unmodified third-party applications. A supported global default picker switch is not available in the documented Windows APIs. This integration is opt-in.

Verified Windows process integration: open multi-select, save with default name without creating the chosen file, folder, path, cancel with no result, [CI 49693225957](https://github.com/aquaori/FileStudio/actions/runs/49693225957). Screenshot evidence includes picker-open.png, picker-save.png, picker-folder.png and picker-path.png. Manual overwrite confirmation, keyboard/accessibility and third-party adapter validation remain outstanding.

Microsoft Common Item Dialog documentation: https://learn.microsoft.com/en-us/windows/win32/shell/common-file-dialog
