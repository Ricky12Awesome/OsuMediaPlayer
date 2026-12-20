cmake_minimum_required(VERSION 3.18)
project(OsuRealmReader LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(REALM_ENABLE_SYNC OFF CACHE BOOL "" FORCE)
set(REALM_ENABLE_ENCRYPTION OFF CACHE BOOL "" FORCE)
set(REALM_ENABLE_GEOSPATIAL OFF CACHE BOOL "" FORCE)
set(REALM_APP_SERVICES OFF CACHE BOOL "" FORCE)
set(REALM_BUILD_LIB_ONLY ON CACHE BOOL "" FORCE)

include(FetchContent)
if(MSVC)
    # Compile zlib with the same CRT as Rust and Realm Core.
    set(ZLIB_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
    FetchContent_Declare(zlib
        GIT_REPOSITORY https://github.com/madler/zlib.git
        GIT_TAG v1.3.1
        GIT_SHALLOW TRUE)
    FetchContent_MakeAvailable(zlib)
    set_target_properties(zlibstatic PROPERTIES
        OUTPUT_NAME osu_realm_zlib
        ARCHIVE_OUTPUT_DIRECTORY_RELEASE "${CMAKE_BINARY_DIR}/lib")
    add_library(ZLIB::ZLIB STATIC IMPORTED)
    set_target_properties(ZLIB::ZLIB PROPERTIES
        IMPORTED_LOCATION "${CMAKE_BINARY_DIR}/lib/osu_realm_zlib.lib"
        INTERFACE_INCLUDE_DIRECTORIES "${zlib_SOURCE_DIR};${zlib_BINARY_DIR}")
    add_dependencies(ZLIB::ZLIB zlibstatic)
endif()
FetchContent_Declare(realm_core
    GIT_REPOSITORY https://github.com/realm/realm-core.git
    GIT_TAG cccb3ca9e26ec452a29f2f0d4050d1e38b8a3d43)
FetchContent_MakeAvailable(realm_core)

add_library(osu_realm STATIC reader.cpp)
target_link_libraries(osu_realm PRIVATE Realm::Storage)
if(MSVC)
    target_compile_definitions(osu_realm PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN)
    target_compile_options(osu_realm PRIVATE /EHsc)
endif()
set_target_properties(osu_realm Storage PROPERTIES
    ARCHIVE_OUTPUT_DIRECTORY_RELEASE "${CMAKE_BINARY_DIR}/lib")
