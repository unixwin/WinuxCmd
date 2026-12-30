# This revision packages file 5.48 with MSVC and TRE portability patches.
# Use a private classic-mode tree so other vcpkg manifests stay untouched.
function(winux_file_magic)
    FetchContent_Declare(winux_magic_ports
        URL https://codeload.github.com/microsoft/vcpkg/tar.gz/9eec002df1cd109f8f104cd966a763daf9751489
        URL_HASH SHA256=0e41e3fc97abf18bd84f52e711eff88ba88726aa316c4f0f41d5bbd7d7b4690e
        SOURCE_SUBDIR unused)
    FetchContent_MakeAvailable(winux_magic_ports)
    set(root "${winux_magic_ports_SOURCE_DIR}")
    if(NOT EXISTS "${root}/vcpkg.exe")
        execute_process(COMMAND cmd /c bootstrap-vcpkg.bat -disableMetrics
            WORKING_DIRECTORY "${root}" COMMAND_ERROR_IS_FATAL ANY)
    endif()
    set(arch x64)
    if(WINUXCMD_PACKAGE_ARCH MATCHES "^(arm64|ARM64|aarch64)$" OR
       CMAKE_C_COMPILER_ARCHITECTURE_ID MATCHES "ARM64" OR
       "$ENV{VSCMD_ARG_TGT_ARCH}" MATCHES "arm64")
        set(arch arm64)
    endif()
    set(triplet "${arch}-windows-static")
    if(NOT USE_STATIC_CRT)
        string(APPEND triplet "-md")
    endif()
    set(prefix "${root}/installed/${triplet}")
    execute_process(COMMAND "${root}/vcpkg.exe" install "libmagic[core]:${triplet}"
        --host-triplet=x64-windows-static --disable-metrics
        --overlay-ports=${CMAKE_SOURCE_DIR}/cmake/vcpkg-overlay
        WORKING_DIRECTORY "${root}" COMMAND_ERROR_IS_FATAL ANY)
    find_package(Python3 COMPONENTS Interpreter REQUIRED)
    set(db "${prefix}/share/libmagic/misc/magic.mgc")
    set(source "${CMAKE_CURRENT_BINARY_DIR}/file_magic_db.c")
    add_custom_command(OUTPUT "${source}"
        COMMAND Python3::Interpreter "${CMAKE_CURRENT_SOURCE_DIR}/scripts/embed_magic.py" "${db}" "${source}"
        DEPENDS "${db}" scripts/embed_magic.py VERBATIM)
    add_library(winux_magic STATIC "${source}")
    target_include_directories(winux_magic PUBLIC "${prefix}/include")
    target_link_libraries(winux_magic PUBLIC "${prefix}/lib/magic.lib" "${prefix}/lib/tre.lib" shlwapi)
    foreach(port libmagic tre)
        install(FILES "${prefix}/share/${port}/copyright" DESTINATION licenses RENAME "${port}.txt")
    endforeach()
endfunction()
winux_file_magic()
