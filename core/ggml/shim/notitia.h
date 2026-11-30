// What Rust calls of whisper.cpp, in plain C types (src/sys.rs declares the same). No function lets a C++ exception
// out: one crossing into Rust would end the app.
#ifndef NOTITIA_H
#define NOTITIA_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    NOTITIA_OK = 0,
    // No file at this path.
    NOTITIA_MISSING = 1,
    // A file, but not a model this library reads whole.
    NOTITIA_UNREADABLE = 2,
    // Asked to stop: what was begun is let go.
    NOTITIA_STOPPED = 3,
    // This input, or the memory.
    NOTITIA_FAILED = 4,
};

// Reads the flag of a stop. Called from the threads of ggml as often as they can: it never blocks.
typedef bool (*notitia_stopped)(void *stop);

typedef struct notitia_whisper notitia_whisper;

const char *notitia_whisper_version(void);

// What whisper.cpp and ggml wanted to log since the process began: they log through a callback that keeps nothing.
uint64_t notitia_swallowed(void);

// `path` in UTF-8. On success, `*model` holds the model and the state its calls reuse.
int notitia_whisper_open(const char *path, int threads, notitia_stopped stopped, void *stop, notitia_whisper **model);

void notitia_whisper_close(notitia_whisper *model);

// One window, 16 kHz on one channel. `language` is a code (fr), `prompt` the end of what was said before, or empty.
// On success, `*segments` says how many `notitia_whisper_segment` can read, until the next call.
int notitia_whisper_run(notitia_whisper *model, const float *samples, int count, const char *language,
                        const char *prompt, notitia_stopped stopped, void *stop, int *segments);

// Times in hundredths of a second from the start of the window. `*text` stays valid until the next call.
int notitia_whisper_segment(notitia_whisper *model, int segment, int64_t *from, int64_t *to, const char **text);

#ifdef __cplusplus
}
#endif

#endif
