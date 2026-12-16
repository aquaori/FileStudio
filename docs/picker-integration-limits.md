# Documented Windows picker integration limits

This supplements the existing picker.md implementation record. Reviewed Microsoft Learn's documented API surfaces, 2026-12-16; this is a documentation assessment, not a new system-wide integration test.

## What the supported APIs permit

| API | Documented role | Implication for FileStudio |
|---|---|---|
| Win32 Common Item Dialog, IFileDialog, IFileOpenDialog, IFileSaveDialog | Application creates Microsoft's dialog implementation, configures file types/options, locations and event callbacks, then obtains its results. | FileStudio can use this for its own dialogs or provide an explicit caller adapter. No documented global replacement setting. |
| IFileDialogCustomize | The caller adds controls to a dialog instance and handles its control events. | Per-dialog customization; does not install FileStudio as the implementation of other applications' file dialogs. |
| Windows App SDK Microsoft.Windows.Storage.Pickers | WinUI/desktop caller creates a picker using its parent WindowId; Windows App SDK 1.8+ offers these path-oriented APIs. | Use for native fallback in our own app. It does not make unrelated apps call our picker. |
| Windows SDK Windows.Storage.Pickers | WinRT pickers return storage items; desktop interop requires HWND initialization. The older APIs have documented elevated-mode restrictions. | Existing third-party apps retain their own picker contract, ownership and permissions. Our JSON path result is not a substitute for a brokered StorageFile capability or FutureAccessList token. |
| Windows.Storage.Pickers.Provider and picker contracts | Eligible apps provide files, a save location and/or cached file updates to the system picker. | A provider can supply content or locations, not replace the picker's window and behavior for every app. Packaged/activation and platform support require separate evaluation. |
| Windows default apps and file/protocol associations | Select the application that handles particular file types or links. | "Open with FileStudio" or a protocol activation is distinct from intercepting Open/Save dialogs. |

Based on these documented surfaces, there is no supported system-wide "default file picker" switch that makes unmodified Win32, WPF/WinForms, WinUI, UWP, browser and other third-party apps display FileStudio's picker. This is a limitation of the documented integration model, not a claim that all undocumented interception techniques are impossible. Registry COM-class substitution, process injection/API hooking and global UI interception are outside the supported architecture and should not be represented as production integrations.

## Product decision

1. Keep FileStudio's own unified picker and the existing explicit external caller contract (`--picker MODE INITIAL_DIR RESULT_FILE …`).
2. Publish small opt-in integrations for cooperating callers, with versioned request/result schema, caller-owned unique result directory, cancellation and clear timeout/exit semantics. Prefer a documented app adapter over interception. Save returns a target and the caller must revalidate paths and implement actual writes/overwrite policy itself.
3. Offer native OS pickers when system Shell locations, storage providers, elevated/security boundaries, or third-party app contracts require them. Preserve focus/owner modality and accessibility when using either picker.
4. Do not advertise global replacement or claim that returning a path transfers an app's sandbox permissions. A future picker-provider integration can be independently prototyped if useful; it does not close the global replacement gap.

## Official Microsoft documentation

- Common Item Dialog: https://learn.microsoft.com/en-us/windows/win32/shell/common-file-dialog
- IFileDialog: https://learn.microsoft.com/en-us/windows/desktop/api/shobjidl_core/nn-shobjidl_core-ifiledialog
- IFileDialogCustomize: https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifiledialogcustomize
- Windows App SDK picker usage and HWND interop: https://learn.microsoft.com/en-us/windows/apps/develop/files/using-file-folder-pickers
- Windows App SDK picker namespace/elevation notes: https://learn.microsoft.com/en-us/windows/windows-app-sdk/api/winrt/microsoft.windows.storage.pickers?view=windows-app-sdk-1.8
- Picker provider namespace: https://learn.microsoft.com/en-us/uwp/api/windows.storage.pickers.provider?view=winrt-26100
- Picker provider sample: https://learn.microsoft.com/en-us/samples/microsoft/windows-universal-samples/filepickercontracts/
- Windows app defaults platform: https://learn.microsoft.com/windows/apps/develop/windows-integration/default-apps-platform
- App capability declarations: https://learn.microsoft.com/windows/apps/package-and-deploy/app-capability-declarations
