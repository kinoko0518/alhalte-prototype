cmake_minimum_required(VERSION 3.16)
project(jargon_vm LANGUAGES CXX C)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

if(DEFINED ENV{LUAU_SRC} AND NOT DEFINED LUAU_SRC)
    set(LUAU_SRC "$ENV{LUAU_SRC}")
endif()

if(NOT LUAU_SRC)
    message(FATAL_ERROR "LUAU_SRC must be set (path to Luau source tree)")
endif()

# Enable C++ exceptions for Luau VM & Compiler under Emscripten
if(EMSCRIPTEN)
    add_compile_options(-fexceptions)
    add_link_options(-fexceptions)
endif()

set(LUAU_BUILD_CLI OFF CACHE BOOL "" FORCE)
set(LUAU_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(LUAU_BUILD_WEB OFF CACHE BOOL "" FORCE)
set(LUAU_WERROR OFF CACHE BOOL "" FORCE)
set(LUAU_EXTERN_C OFF CACHE BOOL "" FORCE)

add_subdirectory("${LUAU_SRC}" "${CMAKE_CURRENT_BINARY_DIR}/luau" EXCLUDE_FROM_ALL)

# Generate embedded_libs.hpp from jargon/lib/abcd.luau and jargon/lib/generast.luau
set(ABCD_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../lib/abcd.luau")
set(GENERAST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../lib/generast.luau")
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${ABCD_PATH}" "${GENERAST_PATH}")

file(READ "${ABCD_PATH}" ABCD_LUAU_SRC)
file(READ "${GENERAST_PATH}" GENERAST_LUAU_SRC)

set(GEN_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
file(MAKE_DIRECTORY "${GEN_DIR}")
file(WRITE "${GEN_DIR}/embedded_libs.hpp"
"#pragma once\n\nnamespace jargon_embedded {\n\nstatic const char* kAbcdSource = R\"JARGON_EMBED_LIB(${ABCD_LUAU_SRC})JARGON_EMBED_LIB\";\n\nstatic const char* kGenerastSource = R\"JARGON_EMBED_LIB(${GENERAST_LUAU_SRC})JARGON_EMBED_LIB\";\n\n} // namespace jargon_embedded\n"
)

add_executable(jargon src/jargon_vm.cpp)
target_include_directories(jargon PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/src" "${GEN_DIR}")
target_link_libraries(jargon PRIVATE Luau.Compiler Luau.VM)

set_target_properties(jargon PROPERTIES
    OUTPUT_NAME "jargon"
    RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/dist"
)

if(EMSCRIPTEN)
    target_link_options(jargon PRIVATE
        -sEXPORT_ES6=1
        -sMODULARIZE=1
        -sEXPORTED_FUNCTIONS=_jargon_execute,_jargon_execute_batch,_jargon_declare,_jargon_inspect,_malloc,_free
        -sEXPORTED_RUNTIME_METHODS=UTF8ToString,stringToUTF8,lengthBytesUTF8
        -sALLOW_MEMORY_GROWTH=1
        -sENVIRONMENT=web,worker,node
        -fexceptions
    )
endif()
