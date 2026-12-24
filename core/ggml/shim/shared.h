// What the shims of whisper.cpp and llama.cpp share, inside the shim only: Rust never sees it.
#ifndef NOTITIA_SHARED_H
#define NOTITIA_SHARED_H

#include <cstdio>

#include "ggml.h"

namespace notitia {

// Nothing a library logs leaves the process: a log may end up where a meeting must not (product rule 1). Counted, for
// notitia_swallowed.
void swallow(enum ggml_log_level level, const char *text, void *data);

// UTF-8 on every system: Windows opens a wide path, or a folder named after Clément is never found.
FILE *open_file(const char *path);

}  // namespace notitia

#endif
