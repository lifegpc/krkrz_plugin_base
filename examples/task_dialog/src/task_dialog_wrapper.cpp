#ifndef ISOLATION_AWARE_ENABLED
#define ISOLATION_AWARE_ENABLED 1
#endif

#include <windows.h>
#include <commctrl.h>

extern "C" HRESULT task_dialog_indirect(
    const TASKDIALOGCONFIG* pTaskConfig,
    int* pnButton,
    int* pnRadioButton,
    BOOL* pfVerificationFlagChecked)
{
    return TaskDialogIndirect(
        pTaskConfig,
        pnButton,
        pnRadioButton,
        pfVerificationFlagChecked);
}
