/*
 * adaptive-runner-v4 -- Windows KMDF Upper Filter Driver (ar_hid_filter.sys)
 *
 * Hardened against technical review:
 *   [IOCTL-01] Upper filter on both Keyboard (kbdclass.sys) and Mouse (mouclass.sys) stacks
 *   [IOCTL-02] Service callback swap on IOCTL_INTERNAL_KEYBOARD_CONNECT and
 *              IOCTL_INTERNAL_MOUSE_CONNECT (single-connect guard returning
 *              STATUS_SHARING_VIOLATION, DISCONNECT -> STATUS_NOT_IMPLEMENTED)
 *   [IOCTL-03] Admin-only Control Device (SDDL_DEVOBJ_SYS_ALL_ADM_ALL), non-power-managed
 *              I/O queues, periodic DISPATCH_LEVEL WDFTIMER DPC ring-buffer flush for
 *              idle-state injection, dynamic HID UnitId tracking, PnP ref-counted
 *              PASSIVE_LEVEL WdfObjectDelete, and multi-device hotplug failover list
 *   [IOCTL-04] Inverted Call IOCTL_AR_WAIT_TRIGGER (WdfIoQueueDispatchManual + cancellation)
 *   [HVCI]     POOL_NX_OPTIN + ExInitializeDriverRuntime(DrvRtPoolNxOptIn) + static rings
 *              (Zero dynamic pool allocations; future allocations MUST use ExAllocatePool2)
 */

#ifndef POOL_NX_OPTIN
#define POOL_NX_OPTIN 1
#endif

#include <ntddk.h>
#include <wdf.h>
#include <kbdmou.h>
#include <ntddkbd.h>
#include <ntddmou.h>
#include <wdmsec.h>

#include "ar_filter_ioctl.h"

#define AR_RING_CAPACITY    256U
#define AR_FLUSH_BATCH_SIZE 16U
#define AR_FLUSH_PERIOD_MS  1UL

typedef enum _AR_STACK_TYPE {
    ArStackUnknown = 0,
    ArStackKeyboard = 1,
    ArStackMouse = 2
} AR_STACK_TYPE;

typedef struct _FILTER_EXTENSION {
    WDFDEVICE                 WdfDevice;
    AR_STACK_TYPE             StackType;
    CONNECT_DATA              UpperConnectData;
    USHORT                    LastUnitId;
    BOOLEAN                   Connected;
    struct _FILTER_EXTENSION *NextFilter;
} FILTER_EXTENSION, *PFILTER_EXTENSION;

WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(FILTER_EXTENSION, ArGetFilterExt)

/* Global control state synchronized under g_StateLock (DISPATCH_LEVEL WDFSPINLOCK). */
static WDFDEVICE           g_ControlDevice = NULL;
static WDFQUEUE            g_TriggerQueue = NULL;
static WDFTIMER            g_FlushTimer = NULL;
static WDFSPINLOCK         g_StateLock = NULL;
static PFILTER_EXTENSION   g_FilterListHead = NULL;
static PFILTER_EXTENSION   g_KbdFilter = NULL;
static PFILTER_EXTENSION   g_MouseFilter = NULL;
static LONG                g_PnpDeviceCount = 0;
static volatile BOOLEAN    g_IsArmed = FALSE;
static volatile BOOLEAN    g_CapsDebounce = FALSE;

/* Static ring buffers drained at DISPATCH_LEVEL by ArFlushEvtTimer DPC. */
static KEYBOARD_INPUT_DATA g_KbdRing[AR_RING_CAPACITY];
static ULONG               g_KbdHead = 0;
static ULONG               g_KbdTail = 0;

static MOUSE_INPUT_DATA    g_MouseRing[AR_RING_CAPACITY];
static ULONG               g_MouseHead = 0;
static ULONG               g_MouseTail = 0;

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD ArEvtDeviceAdd;
static EVT_WDF_IO_QUEUE_IO_INTERNAL_DEVICE_CONTROL ArFilterEvtInternalIoctl;
static EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL ArControlEvtIoDeviceControl;
static EVT_WDF_IO_QUEUE_IO_CANCELED_ON_QUEUE ArTriggerEvtCanceledOnQueue;
static EVT_WDF_TIMER ArFlushEvtTimer;
static EVT_WDF_OBJECT_CONTEXT_CLEANUP ArFilterEvtCleanup;

static VOID
ArPurgeRingsLocked(
    VOID
)
{
    g_KbdHead = 0;
    g_KbdTail = 0;
    g_MouseHead = 0;
    g_MouseTail = 0;
}

static VOID
ArTrackFilterLocked(
    _In_ PFILTER_EXTENSION Ext
)
{
    for (PFILTER_EXTENSION cur = g_FilterListHead; cur != NULL; cur = cur->NextFilter) {
        if (cur == Ext) {
            return;
        }
    }
    Ext->NextFilter = g_FilterListHead;
    g_FilterListHead = Ext;
}

static PFILTER_EXTENSION
ArFindActiveFilterLocked(
    _In_ AR_STACK_TYPE StackType
)
{
    for (PFILTER_EXTENSION cur = g_FilterListHead; cur != NULL; cur = cur->NextFilter) {
        if (cur->Connected &&
            cur->StackType == StackType &&
            cur->UpperConnectData.ClassService != NULL) {
            return cur;
        }
    }
    return NULL;
}

static VOID
ArUntrackFilterLocked(
    _In_ PFILTER_EXTENSION Ext
)
{
    PFILTER_EXTENSION *link = &g_FilterListHead;
    while (*link != NULL) {
        if (*link == Ext) {
            *link = Ext->NextFilter;
            Ext->NextFilter = NULL;
            break;
        }
        link = &((*link)->NextFilter);
    }

    Ext->Connected = FALSE;

    /* Fail over global active pointers to another connected filter instance if present. */
    if (g_KbdFilter == Ext) {
        g_KbdFilter = ArFindActiveFilterLocked(ArStackKeyboard);
    }
    if (g_MouseFilter == Ext) {
        g_MouseFilter = ArFindActiveFilterLocked(ArStackMouse);
    }
}

static VOID
ArCompletePendingTriggerLocked(
    _In_ ULONG EventCode
)
{
    if (g_TriggerQueue == NULL) {
        return;
    }

    WDFREQUEST pendingRequest = NULL;
    NTSTATUS status = WdfIoQueueRetrieveNextRequest(g_TriggerQueue, &pendingRequest);
    if (!NT_SUCCESS(status) || pendingRequest == NULL) {
        return;
    }

    PAR_TRIGGER_EVENT outEvent = NULL;
    size_t outLen = 0;
    status = WdfRequestRetrieveOutputBuffer(
        pendingRequest,
        sizeof(AR_TRIGGER_EVENT),
        (PVOID *)&outEvent,
        &outLen
    );

    if (NT_SUCCESS(status) && outEvent != NULL && outLen >= sizeof(AR_TRIGGER_EVENT)) {
        outEvent->EventCode = EventCode;
        WdfRequestCompleteWithInformation(pendingRequest, STATUS_SUCCESS, sizeof(AR_TRIGGER_EVENT));
    } else {
        WdfRequestComplete(pendingRequest, STATUS_BUFFER_TOO_SMALL);
    }
}

/*
 * [IOCTL-02] Swapped Keyboard Class Service Callback (runs at DISPATCH_LEVEL).
 * Records active physical UnitId and acts as pure pass-through when disarmed.
 */
static VOID
ArKeyboardServiceCallback(
    _In_ PDEVICE_OBJECT DeviceObject,
    _In_ PKEYBOARD_INPUT_DATA InputDataStart,
    _In_ PKEYBOARD_INPUT_DATA InputDataEnd,
    _Inout_ PULONG InputDataConsumed
)
{
    WDFDEVICE wdfDevice = WdfWdmDeviceGetWdfDeviceHandle(DeviceObject);
    PFILTER_EXTENSION ext = ArGetFilterExt(wdfDevice);

    if (!ext->Connected || ext->UpperConnectData.ClassService == NULL) {
        *InputDataConsumed = (ULONG)(InputDataEnd - InputDataStart);
        return;
    }

    ULONG totalPackets = (ULONG)(InputDataEnd - InputDataStart);
    if (totalPackets > 0) {
        ext->LastUnitId = InputDataStart[0].UnitId;
    }

    PSERVICE_CALLBACK_ROUTINE origService =
        (PSERVICE_CALLBACK_ROUTINE)ext->UpperConnectData.ClassService;

    if (!g_IsArmed) {
        origService(
            ext->UpperConnectData.ClassDeviceObject,
            InputDataStart,
            InputDataEnd,
            InputDataConsumed
        );
        return;
    }

    ULONG consumedTotal = 0;

    for (ULONG i = 0; i < totalPackets; ++i) {
        KEYBOARD_INPUT_DATA pkt = InputDataStart[i];
        BOOLEAN isBreak = (pkt.Flags & KEY_BREAK) != 0;

        if (pkt.MakeCode == AR_SCANCODE_CAPSLOCK) {
            WdfSpinLockAcquire(g_StateLock);
            if (!isBreak) {
                if (!g_CapsDebounce) {
                    g_CapsDebounce = TRUE;
                    ArCompletePendingTriggerLocked(AR_TRIGGER_CAPSLOCK);
                }
            } else {
                g_CapsDebounce = FALSE;
            }
            WdfSpinLockRelease(g_StateLock);
            consumedTotal += 1;
            continue;
        }

        if (pkt.MakeCode == AR_SCANCODE_ESC && !isBreak) {
            WdfSpinLockAcquire(g_StateLock);
            ArCompletePendingTriggerLocked(AR_TRIGGER_ESC_ABORT);
            WdfSpinLockRelease(g_StateLock);
        }

        ULONG singleConsumed = 0;
        origService(
            ext->UpperConnectData.ClassDeviceObject,
            &pkt,
            &pkt + 1,
            &singleConsumed
        );
        consumedTotal += singleConsumed;
    }

    *InputDataConsumed = consumedTotal;
}

/*
 * [IOCTL-02] Swapped Mouse Class Service Callback (runs at DISPATCH_LEVEL).
 * Tracks active physical mouse UnitId (important for composite USB HID mice)
 * and forwards physical packets cleanly to mouclass.sys.
 */
static VOID
ArMouseServiceCallback(
    _In_ PDEVICE_OBJECT DeviceObject,
    _In_ PMOUSE_INPUT_DATA InputDataStart,
    _In_ PMOUSE_INPUT_DATA InputDataEnd,
    _Inout_ PULONG InputDataConsumed
)
{
    WDFDEVICE wdfDevice = WdfWdmDeviceGetWdfDeviceHandle(DeviceObject);
    PFILTER_EXTENSION ext = ArGetFilterExt(wdfDevice);

    if (!ext->Connected || ext->UpperConnectData.ClassService == NULL) {
        *InputDataConsumed = (ULONG)(InputDataEnd - InputDataStart);
        return;
    }

    if (InputDataEnd > InputDataStart) {
        ext->LastUnitId = InputDataStart[0].UnitId;
    }

    PSERVICE_CALLBACK_ROUTINE origService =
        (PSERVICE_CALLBACK_ROUTINE)ext->UpperConnectData.ClassService;

    origService(
        ext->UpperConnectData.ClassDeviceObject,
        InputDataStart,
        InputDataEnd,
        InputDataConsumed
    );
}

/*
 * [IOCTL-03] Periodic DISPATCH_LEVEL Timer DPC.
 * Drains queued keyboard and mouse packets into kbdclass.sys / mouclass.sys
 * even when physical HID hardware is completely idle.
 */
static VOID
ArFlushEvtTimer(
    _In_ WDFTIMER Timer
)
{
    UNREFERENCED_PARAMETER(Timer);

    if (g_StateLock == NULL) {
        return;
    }

    KEYBOARD_INPUT_DATA kbdBatch[AR_FLUSH_BATCH_SIZE];
    MOUSE_INPUT_DATA mouseBatch[AR_FLUSH_BATCH_SIZE];
    ULONG kbdCount = 0;
    ULONG mouseCount = 0;
    PSERVICE_CALLBACK_ROUTINE kbdService = NULL;
    PDEVICE_OBJECT kbdClassDevObj = NULL;
    PSERVICE_CALLBACK_ROUTINE mouseService = NULL;
    PDEVICE_OBJECT mouseClassDevObj = NULL;

    WdfSpinLockAcquire(g_StateLock);

    if (!g_IsArmed) {
        ArPurgeRingsLocked();
        WdfSpinLockRelease(g_StateLock);
        return;
    }

    while (kbdCount < AR_FLUSH_BATCH_SIZE && g_KbdHead != g_KbdTail) {
        kbdBatch[kbdCount++] = g_KbdRing[g_KbdHead];
        g_KbdHead = (g_KbdHead + 1U) % AR_RING_CAPACITY;
    }

    while (mouseCount < AR_FLUSH_BATCH_SIZE && g_MouseHead != g_MouseTail) {
        mouseBatch[mouseCount++] = g_MouseRing[g_MouseHead];
        g_MouseHead = (g_MouseHead + 1U) % AR_RING_CAPACITY;
    }

    if (kbdCount > 0 &&
        g_KbdFilter != NULL &&
        g_KbdFilter->Connected &&
        g_KbdFilter->UpperConnectData.ClassService != NULL) {
        kbdService = (PSERVICE_CALLBACK_ROUTINE)g_KbdFilter->UpperConnectData.ClassService;
        kbdClassDevObj = g_KbdFilter->UpperConnectData.ClassDeviceObject;
    }

    if (mouseCount > 0 &&
        g_MouseFilter != NULL &&
        g_MouseFilter->Connected &&
        g_MouseFilter->UpperConnectData.ClassService != NULL) {
        mouseService = (PSERVICE_CALLBACK_ROUTINE)g_MouseFilter->UpperConnectData.ClassService;
        mouseClassDevObj = g_MouseFilter->UpperConnectData.ClassDeviceObject;
    }

    WdfSpinLockRelease(g_StateLock);

    /* ArFlushEvtTimer runs at WdfExecutionLevelDispatch (DISPATCH_LEVEL). */
    if (kbdCount > 0 && kbdService != NULL) {
        ULONG kbdConsumed = 0;
        kbdService(kbdClassDevObj, kbdBatch, kbdBatch + kbdCount, &kbdConsumed);
    }

    if (mouseCount > 0 && mouseService != NULL) {
        ULONG mouseConsumed = 0;
        mouseService(mouseClassDevObj, mouseBatch, mouseBatch + mouseCount, &mouseConsumed);
    }
}

static VOID
ArTriggerEvtCanceledOnQueue(
    _In_ WDFQUEUE Queue,
    _In_ WDFREQUEST Request
)
{
    UNREFERENCED_PARAMETER(Queue);
    WdfRequestComplete(Request, STATUS_CANCELLED);
}

static NTSTATUS
ArCreateControlDevice(
    _In_ WDFDRIVER Driver
)
{
    NTSTATUS status;
    PWDFDEVICE_INIT devInit = NULL;
    WDF_IO_QUEUE_CONFIG ioQueueConfig;
    WDF_IO_QUEUE_CONFIG triggerQueueConfig;
    WDF_TIMER_CONFIG timerConfig;
    WDF_OBJECT_ATTRIBUTES timerAttrs;
    UNICODE_STRING devName;
    UNICODE_STRING symLink;

    devInit = WdfControlDeviceInitAllocate(Driver, &SDDL_DEVOBJ_SYS_ALL_ADM_ALL);
    if (devInit == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    WdfDeviceInitSetDeviceType(devInit, FILE_DEVICE_AR_FILTER);
    WdfDeviceInitSetExclusive(devInit, FALSE);

    RtlInitUnicodeString(&devName, AR_DEVICE_NAME);
    status = WdfDeviceInitAssignName(devInit, &devName);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(devInit);
        return status;
    }

    status = WdfDeviceCreate(&devInit, WDF_NO_OBJECT_ATTRIBUTES, &g_ControlDevice);
    if (!NT_SUCCESS(status)) {
        if (devInit != NULL) {
            WdfDeviceInitFree(devInit);
        }
        return status;
    }

    RtlInitUnicodeString(&symLink, AR_SYMLINK_NAME);
    status = WdfDeviceCreateSymbolicLink(g_ControlDevice, &symLink);
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_ControlDevice);
        g_ControlDevice = NULL;
        return status;
    }

    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&ioQueueConfig, WdfIoQueueDispatchParallel);
    ioQueueConfig.PowerManaged = WdfFalse;
    ioQueueConfig.EvtIoDeviceControl = ArControlEvtIoDeviceControl;

    status = WdfIoQueueCreate(
        g_ControlDevice,
        &ioQueueConfig,
        WDF_NO_OBJECT_ATTRIBUTES,
        NULL
    );
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_ControlDevice);
        g_ControlDevice = NULL;
        return status;
    }

    WDF_IO_QUEUE_CONFIG_INIT(&triggerQueueConfig, WdfIoQueueDispatchManual);
    triggerQueueConfig.PowerManaged = WdfFalse;
    triggerQueueConfig.EvtIoCanceledOnQueue = ArTriggerEvtCanceledOnQueue;

    status = WdfIoQueueCreate(
        g_ControlDevice,
        &triggerQueueConfig,
        WDF_NO_OBJECT_ATTRIBUTES,
        &g_TriggerQueue
    );
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_ControlDevice);
        g_ControlDevice = NULL;
        return status;
    }

    WDF_TIMER_CONFIG_INIT_PERIODIC(&timerConfig, ArFlushEvtTimer, AR_FLUSH_PERIOD_MS);
    WDF_OBJECT_ATTRIBUTES_INIT(&timerAttrs);
    timerAttrs.ParentObject = g_ControlDevice;
    timerAttrs.ExecutionLevel = WdfExecutionLevelDispatch;

    status = WdfTimerCreate(&timerConfig, &timerAttrs, &g_FlushTimer);
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_ControlDevice);
        g_ControlDevice = NULL;
        g_TriggerQueue = NULL;
        return status;
    }

    WdfControlFinishInitializing(g_ControlDevice);
    WdfTimerStart(g_FlushTimer, WDF_REL_TIMEOUT_IN_MS(AR_FLUSH_PERIOD_MS));
    return STATUS_SUCCESS;
}

static VOID
ArControlEvtIoDeviceControl(
    _In_ WDFQUEUE Queue,
    _In_ WDFREQUEST Request,
    _In_ size_t OutputBufferLength,
    _In_ size_t InputBufferLength,
    _In_ ULONG IoControlCode
)
{
    UNREFERENCED_PARAMETER(Queue);
    NTSTATUS status = STATUS_INVALID_DEVICE_REQUEST;
    size_t info = 0;

    switch (IoControlCode) {
    case IOCTL_AR_GET_ARMED: {
        PBOOLEAN armedOut = NULL;
        if (OutputBufferLength < sizeof(BOOLEAN)) {
            status = STATUS_BUFFER_TOO_SMALL;
            break;
        }
        status = WdfRequestRetrieveOutputBuffer(Request, sizeof(BOOLEAN), (PVOID *)&armedOut, NULL);
        if (!NT_SUCCESS(status)) {
            break;
        }

        WdfSpinLockAcquire(g_StateLock);
        *armedOut = g_IsArmed;
        WdfSpinLockRelease(g_StateLock);
        info = sizeof(BOOLEAN);
        status = STATUS_SUCCESS;
        break;
    }

    case IOCTL_AR_SET_ARMED: {
        PBOOLEAN armedIn = NULL;
        if (InputBufferLength < sizeof(BOOLEAN)) {
            status = STATUS_BUFFER_TOO_SMALL;
            break;
        }
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(BOOLEAN), (PVOID *)&armedIn, NULL);
        if (!NT_SUCCESS(status)) {
            break;
        }

        WdfSpinLockAcquire(g_StateLock);
        g_IsArmed = (*armedIn != FALSE);
        if (!g_IsArmed) {
            g_CapsDebounce = FALSE;
            ArPurgeRingsLocked();
        }
        WdfSpinLockRelease(g_StateLock);
        status = STATUS_SUCCESS;
        break;
    }

    case IOCTL_AR_INJECT_KEYBOARD: {
        PAR_KEY_PACKET keyIn = NULL;
        if (InputBufferLength < sizeof(AR_KEY_PACKET)) {
            status = STATUS_BUFFER_TOO_SMALL;
            break;
        }
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(AR_KEY_PACKET), (PVOID *)&keyIn, NULL);
        if (!NT_SUCCESS(status)) {
            break;
        }

        WdfSpinLockAcquire(g_StateLock);
        if (!g_IsArmed ||
            g_KbdFilter == NULL ||
            !g_KbdFilter->Connected ||
            g_KbdFilter->UpperConnectData.ClassService == NULL) {
            status = STATUS_DEVICE_NOT_READY;
        } else {
            ULONG nextTail = (g_KbdTail + 1U) % AR_RING_CAPACITY;
            if (nextTail == g_KbdHead) {
                status = STATUS_INSUFFICIENT_RESOURCES;
            } else {
                KEYBOARD_INPUT_DATA *slot = &g_KbdRing[g_KbdTail];
                RtlZeroMemory(slot, sizeof(*slot));
                slot->UnitId = g_KbdFilter->LastUnitId;
                slot->MakeCode = keyIn->MakeCode;
                slot->Flags = keyIn->Flags;
                g_KbdTail = nextTail;
                status = STATUS_SUCCESS;
            }
        }
        WdfSpinLockRelease(g_StateLock);
        break;
    }

    case IOCTL_AR_INJECT_MOUSE: {
        PAR_MOUSE_PACKET mouseIn = NULL;
        if (InputBufferLength < sizeof(AR_MOUSE_PACKET)) {
            status = STATUS_BUFFER_TOO_SMALL;
            break;
        }
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(AR_MOUSE_PACKET), (PVOID *)&mouseIn, NULL);
        if (!NT_SUCCESS(status)) {
            break;
        }

        WdfSpinLockAcquire(g_StateLock);
        if (!g_IsArmed ||
            g_MouseFilter == NULL ||
            !g_MouseFilter->Connected ||
            g_MouseFilter->UpperConnectData.ClassService == NULL) {
            status = STATUS_DEVICE_NOT_READY;
        } else {
            ULONG nextTail = (g_MouseTail + 1U) % AR_RING_CAPACITY;
            if (nextTail == g_MouseHead) {
                status = STATUS_INSUFFICIENT_RESOURCES;
            } else {
                MOUSE_INPUT_DATA *slot = &g_MouseRing[g_MouseTail];
                RtlZeroMemory(slot, sizeof(*slot));
                slot->UnitId = g_MouseFilter->LastUnitId;
                slot->Flags = mouseIn->Flags;
                slot->ButtonFlags = mouseIn->ButtonFlags;
                slot->ButtonData = mouseIn->ButtonData;
                slot->LastX = mouseIn->LastX;
                slot->LastY = mouseIn->LastY;
                g_MouseTail = nextTail;
                status = STATUS_SUCCESS;
            }
        }
        WdfSpinLockRelease(g_StateLock);
        break;
    }

    case IOCTL_AR_WAIT_TRIGGER: {
        if (OutputBufferLength < sizeof(AR_TRIGGER_EVENT)) {
            status = STATUS_BUFFER_TOO_SMALL;
            break;
        }
        status = WdfRequestForwardToIoQueue(Request, g_TriggerQueue);
        if (NT_SUCCESS(status)) {
            return;
        }
        break;
    }

    default:
        status = STATUS_INVALID_DEVICE_REQUEST;
        break;
    }

    WdfRequestCompleteWithInformation(Request, status, info);
}

static VOID
ArFilterEvtInternalIoctl(
    _In_ WDFQUEUE Queue,
    _In_ WDFREQUEST Request,
    _In_ size_t OutputBufferLength,
    _In_ size_t InputBufferLength,
    _In_ ULONG IoControlCode
)
{
    UNREFERENCED_PARAMETER(OutputBufferLength);
    UNREFERENCED_PARAMETER(InputBufferLength);

    WDFDEVICE device = WdfIoQueueGetDevice(Queue);
    PFILTER_EXTENSION ext = ArGetFilterExt(device);
    NTSTATUS status;

    if (IoControlCode == IOCTL_INTERNAL_KEYBOARD_CONNECT) {
        if (ext->UpperConnectData.ClassService != NULL) {
            WdfRequestComplete(Request, STATUS_SHARING_VIOLATION);
            return;
        }

        PCONNECT_DATA connectData = NULL;
        size_t length = 0;
        status = WdfRequestRetrieveInputBuffer(
            Request,
            sizeof(CONNECT_DATA),
            (PVOID *)&connectData,
            &length
        );
        if (!NT_SUCCESS(status) || connectData == NULL) {
            WdfRequestComplete(Request, status);
            return;
        }

        WdfSpinLockAcquire(g_StateLock);
        ext->StackType = ArStackKeyboard;
        ext->UpperConnectData = *connectData;
        ext->LastUnitId = 0;
        ext->Connected = TRUE;
        ArTrackFilterLocked(ext);
        g_KbdFilter = ext;
        WdfSpinLockRelease(g_StateLock);

        connectData->ClassDeviceObject = WdfDeviceWdmGetDeviceObject(device);
        connectData->ClassService = (PVOID)ArKeyboardServiceCallback;
    } else if (IoControlCode == IOCTL_INTERNAL_KEYBOARD_DISCONNECT ||
               IoControlCode == IOCTL_INTERNAL_MOUSE_DISCONNECT) {
        WdfRequestComplete(Request, STATUS_NOT_IMPLEMENTED);
        return;
    } else if (IoControlCode == IOCTL_INTERNAL_MOUSE_CONNECT) {
        if (ext->UpperConnectData.ClassService != NULL) {
            WdfRequestComplete(Request, STATUS_SHARING_VIOLATION);
            return;
        }

        PCONNECT_DATA connectData = NULL;
        size_t length = 0;
        status = WdfRequestRetrieveInputBuffer(
            Request,
            sizeof(CONNECT_DATA),
            (PVOID *)&connectData,
            &length
        );
        if (!NT_SUCCESS(status) || connectData == NULL) {
            WdfRequestComplete(Request, status);
            return;
        }

        WdfSpinLockAcquire(g_StateLock);
        ext->StackType = ArStackMouse;
        ext->UpperConnectData = *connectData;
        ext->LastUnitId = 0;
        ext->Connected = TRUE;
        ArTrackFilterLocked(ext);
        g_MouseFilter = ext;
        WdfSpinLockRelease(g_StateLock);

        connectData->ClassDeviceObject = WdfDeviceWdmGetDeviceObject(device);
        connectData->ClassService = (PVOID)ArMouseServiceCallback;
    }

    WDF_REQUEST_SEND_OPTIONS options;
    WDF_REQUEST_SEND_OPTIONS_INIT(&options, WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET);

    if (!WdfRequestSend(Request, WdfDeviceGetIoTarget(device), &options)) {
        status = WdfRequestGetStatus(Request);
        WdfRequestComplete(Request, status);
    }
}

static VOID
ArFilterEvtCleanup(
    _In_ WDFOBJECT Object
)
{
    PFILTER_EXTENSION ext = ArGetFilterExt((WDFDEVICE)Object);
    WDFDEVICE controlToDelete = NULL;
    WDFTIMER timerToStop = NULL;

    if (g_StateLock != NULL) {
        WdfSpinLockAcquire(g_StateLock);
        ArUntrackFilterLocked(ext);
        WdfSpinLockRelease(g_StateLock);
    }

    if (InterlockedDecrement(&g_PnpDeviceCount) == 0) {
        WdfSpinLockAcquire(g_StateLock);
        controlToDelete = g_ControlDevice;
        timerToStop = g_FlushTimer;
        g_ControlDevice = NULL;
        g_TriggerQueue = NULL;
        g_FlushTimer = NULL;
        g_IsArmed = FALSE;
        g_CapsDebounce = FALSE;
        ArPurgeRingsLocked();
        WdfSpinLockRelease(g_StateLock);

        if (timerToStop != NULL) {
            WdfTimerStop(timerToStop, FALSE);
        }
        if (controlToDelete != NULL && KeGetCurrentIrql() == PASSIVE_LEVEL) {
            WdfObjectDelete(controlToDelete);
        }
    }
}

NTSTATUS
ArEvtDeviceAdd(
    _In_ WDFDRIVER Driver,
    _Inout_ PWDFDEVICE_INIT DeviceInit
)
{
    WdfFdoInitSetFilter(DeviceInit);

    WDF_OBJECT_ATTRIBUTES attrs;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attrs, FILTER_EXTENSION);
    attrs.EvtCleanupCallback = ArFilterEvtCleanup;

    WDFDEVICE device = NULL;
    NTSTATUS status = WdfDeviceCreate(&DeviceInit, &attrs, &device);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    PFILTER_EXTENSION ext = ArGetFilterExt(device);
    RtlZeroMemory(ext, sizeof(*ext));
    ext->WdfDevice = device;

    WDF_IO_QUEUE_CONFIG queueConfig;
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queueConfig, WdfIoQueueDispatchParallel);
    queueConfig.EvtIoInternalDeviceControl = ArFilterEvtInternalIoctl;

    status = WdfIoQueueCreate(device, &queueConfig, WDF_NO_OBJECT_ATTRIBUTES, NULL);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    if (InterlockedIncrement(&g_PnpDeviceCount) == 1 && g_ControlDevice == NULL) {
        status = ArCreateControlDevice(Driver);
        if (!NT_SUCCESS(status)) {
            InterlockedDecrement(&g_PnpDeviceCount);
            return status;
        }
    }

    return STATUS_SUCCESS;
}

NTSTATUS
DriverEntry(
    _In_ PDRIVER_OBJECT DriverObject,
    _In_ PUNICODE_STRING RegistryPath
)
{
    ExInitializeDriverRuntime(DrvRtPoolNxOptIn);

    WDF_DRIVER_CONFIG config;
    WDF_DRIVER_CONFIG_INIT(&config, ArEvtDeviceAdd);

    WDFDRIVER driver = NULL;
    NTSTATUS status = WdfDriverCreate(
        DriverObject,
        RegistryPath,
        WDF_NO_OBJECT_ATTRIBUTES,
        &config,
        &driver
    );
    if (!NT_SUCCESS(status)) {
        return status;
    }

    return WdfSpinLockCreate(WDF_NO_OBJECT_ATTRIBUTES, &g_StateLock);
}
