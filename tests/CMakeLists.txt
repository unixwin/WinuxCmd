cmake_minimum_required(VERSION 3.30)
project(winuxcmd-tests)

set(CMAKE_INCLUDE_CURRENT_DIR ON)

# The top-level CMakeLists.txt strips /EHc and /EHsc from CMAKE_CXX_FLAGS to
# disable exception handling in the main winuxcmd binary (compiled with /GS-).
# Tests rely on C++ exceptions (Pipeline::run() throws std::runtime_error), so
# we must re-enable /EHsc for all test targets.  Without it, an unhandled
# throw triggers std::terminate → abort → STATUS_STACK_BUFFER_OVERRUN (0xc0000409).
add_compile_options(/EHsc)

file(GLOB WINUX_TEST_FRAMEWORK_SOURCES
        "${CMAKE_CURRENT_SOURCE_DIR}/framework/*.cpp"
)

add_library(test_main STATIC
        ${CMAKE_CURRENT_SOURCE_DIR}/framework/test_main.cpp
)

target_precompile_headers(test_main PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/framework/framework_pch.h
)

list(FILTER WINUX_TEST_FRAMEWORK_SOURCES EXCLUDE REGEX ".*test_main\\.cpp$")

add_library(winux-test STATIC
        ${WINUX_TEST_FRAMEWORK_SOURCES}
)

target_precompile_headers(winux-test PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/framework/framework_pch.h
)

target_include_directories(winux-test
        PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}
)

target_include_directories(test_main
        PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}
)

# Use absolute path for WINUXCMD_BIN_DIR to ensure tests work correctly
# regardless of the current working directory.  Command links are installed
# under usr/bin/ by 'wpm links rebuild', so point there.
file(REAL_PATH "${CMAKE_BINARY_DIR}/usr/bin" WINUXCMD_BIN_DIR_ABSOLUTE)
set(WINUXCMD_BIN_DIR "${WINUXCMD_BIN_DIR_ABSOLUTE}")
target_compile_definitions(winux-test
        PUBLIC
        WINUXCMD_BIN_DIR=L"${WINUXCMD_BIN_DIR}"
)

target_compile_definitions(test_main
        PUBLIC
        WINUXCMD_BIN_DIR=L"${WINUXCMD_BIN_DIR}"
)

file(GLOB_RECURSE ALL_TEST_SOURCES
        "${CMAKE_CURRENT_SOURCE_DIR}/unit/**/*.cpp"
)

list(FILTER ALL_TEST_SOURCES EXCLUDE REGEX ".*/framework/.*")

message(STATUS "=== WinuxCmd Test Configuration ===")
message(STATUS "Found test sources: ${ALL_TEST_SOURCES}")

if(NOT ALL_TEST_SOURCES)
    message(WARNING "No test sources found in tests/unit/ directory!")
else()
    add_executable(winuxcmd-tests
            ${ALL_TEST_SOURCES}
    )

    target_link_libraries(winuxcmd-tests PRIVATE winux-test test_main)

    if(WINUXCMD_ENABLE_PCRE2)
        target_compile_definitions(winuxcmd-tests PRIVATE WINUXCMD_ENABLE_PCRE2)
    endif()
    
    target_include_directories(winuxcmd-tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_precompile_headers(winuxcmd-tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/framework/framework_pch.h)

    include(GoogleTest)
    
    # Only discover individual tests - TestMate will create hierarchy from these
    gtest_discover_tests(winuxcmd-tests
        EXTRA_ARGS ""
        WORKING_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}
        TEST_PREFIX ""
        PROPERTIES LABELS "WinuxCmd"
    )
    
    # Custom targets for convenience (not CTest entries)
    add_custom_target(test-all
        COMMAND $<TARGET_FILE:winuxcmd-tests>
        DEPENDS winuxcmd-tests
        COMMENT "Running all WinuxCmd unit tests..."
    )

    # Runtime check for the LC_CTYPE projection above 0x7F (#1549). The
    # executable lives in the top-level tree (module ABI); the unit-test build
    # carries it so `scripts/build-with-vs.ps1` always produces it, and CTest
    # runs it next to the process-level tests.
    if(TARGET locale-ctype-check)
        add_dependencies(winuxcmd-tests locale-ctype-check)
        add_test(NAME locale-ctype-runtime
                COMMAND $<TARGET_FILE:locale-ctype-check>)
    endif()
    
    add_custom_target(list-tests
        COMMAND $<TARGET_FILE:winuxcmd-tests> --list-tests
        DEPENDS winuxcmd-tests
        COMMENT "Listing all test cases..."
    )
    
    # Auto-detect groups for custom targets only
    set(TEST_GROUPS "")
    foreach(src ${ALL_TEST_SOURCES})
        get_filename_component(test_dir ${src} DIRECTORY)
        file(RELATIVE_PATH rel_path ${CMAKE_CURRENT_SOURCE_DIR}/unit ${test_dir})
        get_filename_component(group_name ${rel_path} NAME)
        
        if(NOT "${group_name}" STREQUAL "" AND NOT "${group_name}" IN_LIST TEST_GROUPS)
            list(APPEND TEST_GROUPS ${group_name})
            add_custom_target(test-${group_name}
                COMMAND $<TARGET_FILE:winuxcmd-tests> --gtest_filter=${group_name}.*
                DEPENDS winuxcmd-tests
                COMMENT "Running ${group_name} tests..."
            )
        endif()
    endforeach()
endif()

option(EXCLUDE_TESTS_FROM_DEFAULT_BUILD "Exclude test targets from default build" OFF)
if(EXCLUDE_TESTS_FROM_DEFAULT_BUILD)
    set_property(TARGET winuxcmd-tests PROPERTY EXCLUDE_FROM_DEFAULT_BUILD TRUE)
    add_custom_target(build-tests
            COMMAND ${CMAKE_COMMAND} --build ${CMAKE_BINARY_DIR} --target winuxcmd-tests
            COMMENT "Building test executable..."
    )
endif()

# Create command links for testing
find_program(POWERSHELL_EXE powershell REQUIRED)

# Use CMAKE_RUNTIME_OUTPUT_DIRECTORY directly instead of trying to get it from target
# This is more reliable as it's set before targets are processed
if(NOT CMAKE_RUNTIME_OUTPUT_DIRECTORY)
    set(CMAKE_RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}")
endif()

# Get the path to winuxcmd.exe (it should be in the same directory)
set(WINUXCMD_EXE_PATH "${CMAKE_RUNTIME_OUTPUT_DIRECTORY}/winuxcmd.exe")

# Custom target to create command links through WinuxCmd itself.
# WPM owns link generation; scripts/create_links.ps1 is only a compatibility wrapper.
add_custom_target(create-test-links
    COMMAND $<TARGET_FILE:winuxcmd> wpm links rebuild --root "${CMAKE_RUNTIME_OUTPUT_DIRECTORY}" --force
    WORKING_DIRECTORY ${CMAKE_RUNTIME_OUTPUT_DIRECTORY}
    DEPENDS winuxcmd
    COMMENT "Creating WinuxCmd command links in ${CMAKE_RUNTIME_OUTPUT_DIRECTORY}..."
    VERBATIM
)

# Make sure links are created before running tests
add_dependencies(winuxcmd-tests create-test-links)

add_test(
    NAME winux_activate_profile_cleanup
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_activate_profile_cleanup_test.ps1"
)
set_tests_properties(winux_activate_profile_cleanup PROPERTIES LABELS "WinuxCmd;PowerShell")

# Exercise the installer function with an in-memory PATH, never the user profile.
add_test(
    NAME winux_activate_user_path
    COMMAND ${POWERSHELL_EXE} -NoProfile -NonInteractive -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_activate_user_path_test.ps1"
)
set_tests_properties(winux_activate_user_path PROPERTIES LABELS "WinuxCmd;PowerShell")

add_test(
    NAME winux_command_discovery
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_command_discovery_test.ps1"
)
set_tests_properties(winux_command_discovery PROPERTIES LABELS "WinuxCmd;PowerShell")

add_test(
    NAME winux_winget_discovery
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_winget_discovery_test.ps1"
)
set_tests_properties(winux_winget_discovery PROPERTIES LABELS "WinuxCmd;PowerShell")

add_test(
    NAME winux_installer_root_discovery
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_installer_root_discovery_test.ps1"
)
set_tests_properties(winux_installer_root_discovery PROPERTIES LABELS "WinuxCmd;PowerShell")

# Activation lifecycle: activate must leave the shell exactly as it was before,
# deactivate must restore that state byte for byte (environment, aliases,
# encodings, event subscribers) in pwsh, Windows PowerShell and CMD at both
# /v:off and /v:on.  The real binary is passed in so the fixture links are
# genuine WinuxCmd processes rather than renamed cmd.exe (#2035).
add_test(
    NAME winux_activation_lifecycle
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_activation_lifecycle_test.ps1"
            -WinuxCmdPath "$<TARGET_FILE:winuxcmd>"
)
set_tests_properties(winux_activation_lifecycle PROPERTIES LABELS "WinuxCmd;PowerShell")

# AutoRun ownership: --install must chain and preserve a foreign
# HKCU\...\Command Processor\AutoRun (and its byte-identical restore on
# --uninstall), must not self-chain on a second install, and must never
# delete a value it did not write.  The test redirects the key through
# WINUXCMD_AUTORUN_KEY and the generated script through
# WINUXCMD_AUTORUN_SCRIPT, so it never touches the real shell.
add_test(
    NAME winux_autorun_ownership
    COMMAND ${POWERSHELL_EXE} -NoProfile -ExecutionPolicy Bypass -File
            "${CMAKE_CURRENT_SOURCE_DIR}/scripts/winux_autorun_ownership_test.ps1"
            -WinuxCmdPath "$<TARGET_FILE:winuxcmd>"
)
set_tests_properties(winux_autorun_ownership PROPERTIES LABELS "WinuxCmd;PowerShell")

# Also add dependency to test-all target
if(TARGET test-all)
    add_dependencies(test-all create-test-links)
endif()

# Add dependency to individual test group targets
foreach(src ${ALL_TEST_SOURCES})
    get_filename_component(test_dir ${src} DIRECTORY)
    file(RELATIVE_PATH rel_path ${CMAKE_CURRENT_SOURCE_DIR}/unit ${test_dir})
    get_filename_component(group_name ${rel_path} NAME)
    
    if(NOT "${group_name}" STREQUAL "" AND NOT "${group_name}" IN_LIST TEST_GROUPS)
        if(TARGET test-${group_name})
            add_dependencies(test-${group_name} create-test-links)
        endif()
    endif()
endforeach()
