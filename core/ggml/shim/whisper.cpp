// The door between Rust and whisper.cpp. Each function catches what C++ throws (an allocation that fails, a fault of
// the model), and reads the file itself: whisper.cpp's own loader ignores a short read and takes a file cut after its
// header for an empty model.

#include "notitia.h"

#include <atomic>
#include <cerrno>
#include <cstdio>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>

#include "ggml.h"
#include "whisper.h"

#ifdef _WIN32
#include <windows.h>
#endif

struct notitia_whisper {
    whisper_context *context;
    whisper_state *state;
    int threads;
};

namespace {

std::atomic<uint64_t> swallowed{0};
std::once_flag quieted;

// Nothing a library logs leaves the process: a log may end up where a meeting must not (product rule 1).
void swallow(enum ggml_log_level, const char *, void *) {
    swallowed.fetch_add(1, std::memory_order_relaxed);
}

// Once for the process, before the first model: the callback is global to whisper.cpp and to ggml.
void quiet() {
    std::call_once(quieted, [] {
        whisper_log_set(swallow, nullptr);
        ggml_log_set(swallow, nullptr);
    });
}

// UTF-8 on every system: Windows opens a wide path, or a folder named after Clément is never found.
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

struct Reading {
    FILE *file;
    notitia_stopped stopped;
    void *stop;
    bool halted;
    bool broken;
};

// What is missing is zeros, never the bytes that were there before: whisper.cpp reads into fields it did not set.
size_t read(void *context, void *output, size_t size) {
    auto *reading = static_cast<Reading *>(context);
    size_t got = std::fread(output, 1, size, reading->file);
    if (got < size) {
        std::memset(static_cast<char *>(output) + got, 0, size - got);
        reading->broken = reading->broken || std::ferror(reading->file) != 0;
    }
    return got;
}

// Asked between two tensors only: a stop then ends the loading as the end of the file would, never inside a header
// whisper.cpp would read as garbage.
bool at_end(void *context) {
    auto *reading = static_cast<Reading *>(context);
    if (!reading->halted && reading->stopped(reading->stop)) {
        reading->halted = true;
    }
    return reading->halted || std::feof(reading->file) != 0;
}

// The file is closed by whoever opened it.
void keep_open(void *) {}

struct Closing {
    void operator()(FILE *file) const { std::fclose(file); }
};

struct Freeing {
    void operator()(whisper_context *context) const { whisper_free(context); }
};

}  // namespace

extern "C" {

const char *notitia_whisper_version(void) {
    return whisper_version();
}

uint64_t notitia_swallowed(void) {
    return swallowed.load(std::memory_order_relaxed);
}

int notitia_whisper_open(const char *path, int threads, notitia_stopped stopped, void *stop, notitia_whisper **model) {
    *model = nullptr;
    try {
        quiet();
        std::unique_ptr<FILE, Closing> file(open_file(path));
        if (!file) {
            return errno == ENOENT ? NOTITIA_MISSING : NOTITIA_UNREADABLE;
        }
        Reading reading{file.get(), stopped, stop, false, false};
        whisper_model_loader loader{&reading, read, at_end, keep_open};
        whisper_context_params params = whisper_context_default_params();
        params.use_gpu = false;
        params.flash_attn = true;
        std::unique_ptr<whisper_context, Freeing> context(whisper_init_with_params_no_state(&loader, params));
        if (reading.halted) {
            return NOTITIA_STOPPED;
        }
        if (!context || reading.broken) {
            return NOTITIA_UNREADABLE;
        }
        whisper_state *state = whisper_init_state(context.get());
        if (!state) {
            return NOTITIA_FAILED;
        }
        *model = new notitia_whisper{context.release(), state, threads};
        return NOTITIA_OK;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

void notitia_whisper_close(notitia_whisper *model) {
    if (!model) {
        return;
    }
    try {
        whisper_free_state(model->state);
        whisper_free(model->context);
    } catch (...) {
    }
    delete model;
}

int notitia_whisper_run(notitia_whisper *model, const float *samples, int count, const char *language,
                        const char *prompt, notitia_stopped stopped, void *stop, int *segments) {
    *segments = 0;
    try {
        whisper_full_params params = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
        params.n_threads = model->threads;
        params.translate = false;
        // Each window stands alone: the end of what was said before comes as the prompt, the same after a launch.
        params.no_context = true;
        params.no_timestamps = false;
        params.single_segment = false;
        params.print_special = false;
        params.print_progress = false;
        params.print_realtime = false;
        params.print_timestamps = false;
        params.language = language;
        params.detect_language = false;
        params.initial_prompt = prompt[0] != '\0' ? prompt : nullptr;
        params.suppress_blank = true;
        params.suppress_nst = true;
        params.abort_callback = stopped;
        params.abort_callback_user_data = stop;
        int failed = whisper_full_with_state(model->context, model->state, params, samples, count);
        if (stopped(stop)) {
            return NOTITIA_STOPPED;
        }
        if (failed != 0) {
            return NOTITIA_FAILED;
        }
        *segments = whisper_full_n_segments_from_state(model->state);
        return NOTITIA_OK;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

int notitia_whisper_segment(notitia_whisper *model, int segment, int64_t *from, int64_t *to, const char **text) {
    try {
        if (segment < 0 || segment >= whisper_full_n_segments_from_state(model->state)) {
            return NOTITIA_FAILED;
        }
        *from = whisper_full_get_segment_t0_from_state(model->state, segment);
        *to = whisper_full_get_segment_t1_from_state(model->state, segment);
        *text = whisper_full_get_segment_text_from_state(model->state, segment);
        return *text ? NOTITIA_OK : NOTITIA_FAILED;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

}  // extern "C"
