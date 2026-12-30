# Upstream xiaozhuai/getopt-win32 has been deleted from GitHub, so the
# getopt-win32 port in the pinned vcpkg snapshot can no longer download
# its sources and every WinuxCmd Windows build fails while configuring
# libmagic. The exact tree of the pinned commit
# b69a586f0b1aa37b77c3cf0a9dedba1900007678 was recovered from Software
# Heritage (directory 9ac21fea6358ac5f30a1782cdebd5a2363926def) and is
# vendored under src/; every file's git blob hash was verified against
# the Software Heritage directory listing, and the assembled tree
# hashes to the archived directory id. This portfile mirrors the
# snapshot portfile step for step; only the source origin changed.
set(SOURCE_PATH "${CURRENT_BUILDTREES_DIR}/src")
file(REMOVE_RECURSE "${SOURCE_PATH}")
file(COPY "${CMAKE_CURRENT_LIST_DIR}/src" DESTINATION "${CURRENT_BUILDTREES_DIR}")

file(COPY "${CMAKE_CURRENT_LIST_DIR}/CMakeLists.txt" DESTINATION "${SOURCE_PATH}")

vcpkg_cmake_configure(SOURCE_PATH "${SOURCE_PATH}")
vcpkg_cmake_install()
# Deviation from the snapshot portfile: vcpkg_fixup_pkgconfig() is
# omitted. This port's CMakeLists installs no .pc files, so the step
# has nothing to fix up; under the pinned snapshot it still makes
# vcpkg download its pinned msys2 pkgconf package, which the msys2
# rolling mirrors no longer carry (404 on every mirror), and that
# dead download failed the whole libmagic configure.

file(COPY "${SOURCE_PATH}/getopt.h" DESTINATION "${CURRENT_PACKAGES_DIR}/include")

if (VCPKG_LIBRARY_LINKAGE STREQUAL "static")
    vcpkg_replace_string(
        "${CURRENT_PACKAGES_DIR}/include/getopt.h"
        "defined(STATIC_GETOPT)"
        "1"
    )
endif()

vcpkg_cmake_config_fixup(
    CONFIG_PATH  "share/unofficial-getopt-win32"
    PACKAGE_NAME "unofficial-getopt-win32"
)

file(REMOVE_RECURSE "${CURRENT_PACKAGES_DIR}/debug/share")

vcpkg_install_copyright(FILE_LIST "${SOURCE_PATH}/LICENSE")
file(INSTALL "${CMAKE_CURRENT_LIST_DIR}/usage" DESTINATION "${CURRENT_PACKAGES_DIR}/share/${PORT}")
set(VCPKG_POLICY_ALLOW_RESTRICTED_HEADERS "enabled")
