# The C and C++ of the core in one build, with one toolchain: whisper.cpp and its ggml, llama.cpp on that same ggml, then
# the shim Rust calls (shim/notitia.h). Each is a part here, never the project: built alone, whisper.cpp writes into its
# own sources.
# 3.15 at least: before it, CMake picks the C runtime of MSVC itself, whatever build.rs asks.
cmake_minimum_required(VERSION 3.15)
project(notitia_ggml C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Text models, for the feature `llama` of the crate: a build of whisper alone compiles none of it.
option(NOTITIA_LLAMA "llama.cpp, on the ggml of whisper.cpp" OFF)

add_subdirectory(whisper.cpp)
set(SHIM shim/shared.cpp shim/whisper.cpp)
if (NOTITIA_LLAMA)
    # llama.cpp builds its own ggml only when no target ggml exists: whisper.cpp's is used, so one ggml is linked.
    add_subdirectory(llama.cpp)
    list(APPEND SHIM shim/llama.cpp)
endif()

add_library(notitia_shim STATIC ${SHIM})
target_include_directories(notitia_shim PRIVATE shim)
target_link_libraries(notitia_shim PRIVATE whisper)
if (NOTITIA_LLAMA)
    target_link_libraries(notitia_shim PRIVATE llama)
endif()
install(TARGETS notitia_shim ARCHIVE DESTINATION lib)
