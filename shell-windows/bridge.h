#pragma once
#include <stdint.h>

// UTF-8 inputs are borrowed only for the duration of a call. JSON is decoded
// once in Rust. Paths come only from the native dialog completion callback.
extern "C" {
int cu_shell_main(const char* html, const wchar_t* profile, int smoke);
void cu_host_emit(uint32_t action, uint64_t id, const char* json) noexcept;
int cu_core_dispatch(const char* json);
void cu_core_dialog(uint64_t id, int status, const char* path);
void cu_core_tray(int available);
}
enum Action : uint32_t {
    Message, Folder, Executable, Notify, TestPass, TestFail
};
