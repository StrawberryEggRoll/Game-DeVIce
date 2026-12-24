// SPDX-License-Identifier: GPL-3.0-only
// VODKA keeps PlayStation pads out of SDL to drive feedback itself. Read only
// our own shared input handle, without registering for the game's WM_INPUT.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdlib.h>

typedef struct {
    HANDLE device;
    OVERLAPPED read;
    BOOL pending;
    BYTE bytes[128];
} SonyReader;

SonyReader *gd_sony_open(unsigned *product, unsigned *bluetooth) {
    RAWINPUTDEVICELIST entries[256];
    UINT count = ARRAYSIZE(entries);
    UINT n = GetRawInputDeviceList(entries, &count, sizeof(entries[0]));
    if (n == (UINT)-1) return NULL;
    for (UINT i = 0; i < n; ++i) {
        if (entries[i].dwType != RIM_TYPEHID) continue;
        HANDLE id = entries[i].hDevice;
        RID_DEVICE_INFO info = {0};
        UINT len = info.cbSize = sizeof(info);
        if (GetRawInputDeviceInfoW(id, RIDI_DEVICEINFO, &info, &len) == (UINT)-1 ||
            info.hid.dwVendorId != 0x054c || info.hid.usUsagePage != 1 ||
            (info.hid.usUsage != 5 && info.hid.usUsage != 4)) continue;
        switch (info.hid.dwProductId) {
        case 0x0ce6: case 0x0df2: // DualSense, Edge
        case 0x05c4: case 0x09cc: case 0x0ba0: break; // DualShock 4
        default: continue;
        }
        WCHAR path[1024] = {0};
        len = ARRAYSIZE(path) - 1;
        if (GetRawInputDeviceInfoW(id, RIDI_DEVICENAME, path, &len) == (UINT)-1) continue;
        HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
                                  NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
        if (file == INVALID_HANDLE_VALUE) continue;
        SonyReader *r = calloc(1, sizeof(*r));
        if (!r) { CloseHandle(file); return NULL; }
        r->device = file;
        // No other I/O is issued on this handle so it can signal the read.
        *product = info.hid.dwProductId;
        *bluetooth = wcsstr(path, L"00001124") != NULL;
        return r;
    }
    return NULL;
}

// One nonblocking report. Keep both the OVERLAPPED and destination alive
// until Windows has completed the read, including during cancellation.
int gd_sony_read(SonyReader *r, BYTE out[128]) {
    DWORD n = 0;
    if (!r->pending) {
        ZeroMemory(&r->read, sizeof(r->read));
        if (!ReadFile(r->device, r->bytes, sizeof(r->bytes), &n, &r->read)) {
            if (GetLastError() != ERROR_IO_PENDING) return -1;
            r->pending = TRUE;
            return 0;
        }
    } else {
        if (!GetOverlappedResult(r->device, &r->read, &n, FALSE)) {
            if (GetLastError() == ERROR_IO_INCOMPLETE) return 0;
            r->pending = FALSE;
            return -1;
        }
        r->pending = FALSE;
    }
    if (!n || n > sizeof(r->bytes)) return -1;
    CopyMemory(out, r->bytes, n);
    return (int)n;
}

void gd_sony_close(SonyReader *r) {
    if (r->pending) {
        DWORD n;
        CancelIoEx(r->device, &r->read);
        GetOverlappedResult(r->device, &r->read, &n, TRUE);
    }
    CloseHandle(r->device);
    free(r);
}
