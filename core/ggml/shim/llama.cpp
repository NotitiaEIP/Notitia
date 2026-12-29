// The door between Rust and llama.cpp. Each function catches what C++ throws (an allocation that fails, a fault of the
// model): llama.cpp itself turns a file it cannot read into a null model rather than an exception.

#include "notitia.h"

#include <algorithm>
#include <cerrno>
#include <cstdio>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#include "llama.h"
#include "shared.h"

struct notitia_llama {
    llama_model *model;
    llama_context *context;
    const llama_vocab *vocab;
    std::string reply;
};

namespace {

std::once_flag quieted;

// Once for the process, before the first model: llama.cpp hands its callback to ggml too.
void quiet() {
    std::call_once(quieted, [] {
        llama_log_set(notitia::swallow, nullptr);
        llama_backend_init();
    });
}

struct Loading {
    notitia_stopped stopped;
    void *stop;
    bool halted;
};

// Called between two tensors: false ends the loading, and llama.cpp lets go of what it read.
bool loading(float, void *context) {
    auto *load = static_cast<Loading *>(context);
    if (!load->halted && load->stopped(load->stop)) {
        load->halted = true;
    }
    return !load->halted;
}

struct Freeing {
    void operator()(llama_model *model) const { llama_model_free(model); }
    void operator()(llama_sampler *sampler) const { llama_sampler_free(sampler); }
};

bool tokenize(const llama_vocab *vocab, const char *text, std::vector<llama_token> &tokens) {
    int length = static_cast<int>(std::char_traits<char>::length(text));
    int needed = -llama_tokenize(vocab, text, length, nullptr, 0, false, true);
    if (needed < 0) {
        return false;
    }
    tokens.resize(static_cast<size_t>(needed));
    return llama_tokenize(vocab, text, length, tokens.data(), needed, false, true) == needed;
}

// A token holds more than a word at times: asked again with the length it needs.
bool append(const llama_vocab *vocab, llama_token token, std::string &reply) {
    char piece[256];
    int length = llama_token_to_piece(vocab, token, piece, sizeof piece, 0, false);
    if (length >= 0) {
        reply.append(piece, static_cast<size_t>(length));
        return true;
    }
    std::string longer(static_cast<size_t>(-length), '\0');
    if (llama_token_to_piece(vocab, token, longer.data(), -length, 0, false) != -length) {
        return false;
    }
    reply += longer;
    return true;
}

}  // namespace

extern "C" {

int notitia_llama_open(const char *path, int context, int threads, notitia_stopped stopped, void *stop,
                       notitia_llama **model) {
    *model = nullptr;
    try {
        quiet();
        FILE *file = notitia::open_file(path);
        if (!file) {
            return errno == ENOENT ? NOTITIA_MISSING : NOTITIA_UNREADABLE;
        }
        std::fclose(file);
        Loading load{stopped, stop, false};
        llama_model_params params = llama_model_default_params();
        params.n_gpu_layers = 0;
        params.progress_callback = loading;
        params.progress_callback_user_data = &load;
        std::unique_ptr<llama_model, Freeing> read(llama_model_load_from_file(path, params));
        if (load.halted) {
            return NOTITIA_STOPPED;
        }
        if (!read) {
            return NOTITIA_UNREADABLE;
        }
        llama_context_params settings = llama_context_default_params();
        settings.n_ctx = static_cast<uint32_t>(context);
        settings.n_threads = threads;
        settings.n_threads_batch = threads;
        settings.no_perf = true;
        llama_context *opened = llama_init_from_model(read.get(), settings);
        if (!opened) {
            return NOTITIA_FAILED;
        }
        const llama_vocab *vocab = llama_model_get_vocab(read.get());
        *model = new notitia_llama{read.release(), opened, vocab, {}};
        return NOTITIA_OK;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

void notitia_llama_close(notitia_llama *model) {
    if (!model) {
        return;
    }
    try {
        llama_free(model->context);
        llama_model_free(model->model);
    } catch (...) {
    }
    delete model;
}

int notitia_llama_tokens(notitia_llama *model, const char *text, int *count) {
    *count = 0;
    try {
        std::vector<llama_token> tokens;
        if (!tokenize(model->vocab, text, tokens)) {
            return NOTITIA_FAILED;
        }
        *count = static_cast<int>(tokens.size());
        return NOTITIA_OK;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

int notitia_llama_write(notitia_llama *model, const char *prompt, int longest, float repetition,
                        notitia_stopped stopped, void *stop, const char **reply) {
    *reply = nullptr;
    try {
        model->reply.clear();
        llama_context *context = model->context;
        llama_set_abort_callback(context, stopped, stop);
        // Each call stands alone: the tokens of the call before are forgotten, their 448 MB written over only as needed.
        llama_memory_clear(llama_get_memory(context), false);
        std::vector<llama_token> tokens;
        if (!tokenize(model->vocab, prompt, tokens) || tokens.empty() || longest <= 0) {
            return NOTITIA_FAILED;
        }
        int room = static_cast<int>(llama_n_ctx(context));
        if (static_cast<int>(tokens.size()) > room - longest) {
            return NOTITIA_FAILED;
        }
        std::unique_ptr<llama_sampler, Freeing> chain(llama_sampler_chain_init(llama_sampler_chain_default_params()));
        // transformers penalises every token of the conversation, the prompt included: the penalty looks as far back
        // as the context goes, and is told the prompt first.
        llama_sampler_chain_add(chain.get(), llama_sampler_init_penalties(llama_vocab_n_tokens(model->vocab), room,
                                                                          repetition, 0.0f, 0.0f));
        llama_sampler_chain_add(chain.get(), llama_sampler_init_greedy());
        for (llama_token token : tokens) {
            llama_sampler_accept(chain.get(), token);
        }
        int batch = static_cast<int>(llama_n_batch(context));
        for (size_t at = 0; at < tokens.size(); at += static_cast<size_t>(batch)) {
            int count = static_cast<int>(std::min(tokens.size() - at, static_cast<size_t>(batch)));
            if (llama_decode(context, llama_batch_get_one(tokens.data() + at, count)) != 0) {
                return stopped(stop) ? NOTITIA_STOPPED : NOTITIA_FAILED;
            }
        }
        for (int written = 0; written < longest; written++) {
            llama_token next = llama_sampler_sample(chain.get(), context, -1);
            if (llama_vocab_is_eog(model->vocab, next)) {
                break;
            }
            if (!append(model->vocab, next, model->reply)) {
                return NOTITIA_FAILED;
            }
            if (llama_decode(context, llama_batch_get_one(&next, 1)) != 0) {
                return stopped(stop) ? NOTITIA_STOPPED : NOTITIA_FAILED;
            }
        }
        if (stopped(stop)) {
            return NOTITIA_STOPPED;
        }
        *reply = model->reply.c_str();
        return NOTITIA_OK;
    } catch (...) {
        return NOTITIA_FAILED;
    }
}

}  // extern "C"
