# The C and C++ of the core in one build, with one toolchain: whisper.cpp and its ggml, then the shim Rust calls
# (shim/notitia.h). whisper.cpp is a part here, never the project: built alone, it writes into its own sources.
# 3.15 at least: before it, CMake picks the C runtime of MSVC itself, whatever build.rs asks.
cmake_minimum_required(VERSION 3.15)
project(notitia_ggml C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_subdirectory(whisper.cpp)

add_library(notitia_shim STATIC shim/whisper.cpp)
target_include_directories(notitia_shim PRIVATE shim)
target_link_libraries(notitia_shim PRIVATE whisper)
install(TARGETS notitia_shim ARCHIVE DESTINATION lib)
