#include "shared.h"

#include <atomic>
#include <cerrno>
#include <cstdint>
#include <string>

#include "notitia.h"

#ifdef _WIN32
#include <windows.h>
#endif

namespace {

std::atomic<uint64_t> swallowed{0};

}  // namespace

namespace notitia {

void swallow(enum ggml_log_level, const char *, void *) {
    swallowed.fetch_add(1, std::memory_order_relaxed);
}

FILE *open_file(const char *path) {
#ifdef _WIN32
    int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, nullptr, 0);
    if (length <= 0) {
        errno = EINVAL;
        return nullptr;
    }
    std::wstring wide(static_cast<size_t>(length), L'\0');
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, wide.data(), length);
    return _wfopen(wide.c_str(), L"rb");
#else
    return std::fopen(path, "rb");
#endif
}

}  // namespace notitia

extern "C" uint64_t notitia_swallowed(void) {
    return swallowed.load(std::memory_order_relaxed);
}
