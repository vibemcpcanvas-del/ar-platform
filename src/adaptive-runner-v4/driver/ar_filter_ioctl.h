/*
 * adaptive-runner-v4 -- Shared KMDF / User-Mode IOCTL Contract ([IOCTL-04])
 * Control device: \\Device\\ArHidFilter  (user-mode: \\.\ArHidFilter)
 */

#ifndef AR_FILTER_IOCTL_H
#define AR_FILTER_IOCTL_H

#ifdef _KERNEL_MODE
#include <ntddk.h>
#else
#include <windows.h>
#include <winioctl.h>
#endif

#define FILE_DEVICE_AR_FILTER 0x8000

#define AR_DEVICE_NAME        L"\\Device\\ArHidFilter"
#define AR_SYMLINK_NAME       L"\\DosDevices\\ArHidFilter"
#define AR_USER_DEVICE_PATH   L"\\\\.\\ArHidFilter"

/* [IOCTL-04] Control Codes */
#define IOCTL_AR_SET_ARMED \
    CTL_CODE(FILE_DEVICE_AR_FILTER, 0x800, METHOD_BUFFERED, FILE_WRITE_ACCESS)

#define IOCTL_AR_INJECT_KEYBOARD \
    CTL_CODE(FILE_DEVICE_AR_FILTER, 0x801, METHOD_BUFFERED, FILE_WRITE_ACCESS)

#define IOCTL_AR_INJECT_MOUSE \
    CTL_CODE(FILE_DEVICE_AR_FILTER, 0x802, METHOD_BUFFERED, FILE_WRITE_ACCESS)

#define IOCTL_AR_WAIT_TRIGGER \
    CTL_CODE(FILE_DEVICE_AR_FILTER, 0x803, METHOD_BUFFERED, FILE_READ_ACCESS)

#define IOCTL_AR_GET_ARMED \
    CTL_CODE(FILE_DEVICE_AR_FILTER, 0x804, METHOD_BUFFERED, FILE_READ_ACCESS)

/* Trigger event codes returned by IOCTL_AR_WAIT_TRIGGER */
#define AR_TRIGGER_CAPSLOCK   1UL
#define AR_TRIGGER_ESC_ABORT  2UL

/* Hardware scan codes */
#define AR_SCANCODE_ESC       0x01
#define AR_SCANCODE_CAPSLOCK  0x3A

#pragma pack(push, 1)

typedef struct _AR_KEY_PACKET {
    USHORT MakeCode;
    USHORT Flags; /* KEY_MAKE = 0x00, KEY_BREAK = 0x01, KEY_E0 = 0x02, KEY_E1 = 0x04 */
} AR_KEY_PACKET, *PAR_KEY_PACKET;

typedef struct _AR_MOUSE_PACKET {
    USHORT Flags;
    USHORT ButtonFlags;
    USHORT ButtonData;
    LONG   LastX;
    LONG   LastY;
} AR_MOUSE_PACKET, *PAR_MOUSE_PACKET;

typedef struct _AR_TRIGGER_EVENT {
    ULONG EventCode;
} AR_TRIGGER_EVENT, *PAR_TRIGGER_EVENT;

#pragma pack(pop)

#endif /* AR_FILTER_IOCTL_H */
