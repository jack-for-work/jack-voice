cmake_minimum_required(VERSION 3.26)
project(jack_voice_onnxruntime LANGUAGES C CXX)

# Use the upstream onnxruntime target to find the static component libraries,
# like pykeio/ort-artifacts at f267947bba782f315bd667b9b2a607ab51363445.
# Do not build a shared library or package its import library.
add_subdirectory("${ORT_SOURCE}/cmake" onnxruntime EXCLUDE_FROM_ALL)

function(collect_static_libraries target)
    if(NOT TARGET "${target}")
        return()
    endif()
    get_target_property(alias "${target}" ALIASED_TARGET)
    if(alias)
        set(target "${alias}")
    endif()
    get_property(visited GLOBAL PROPERTY "ort_static_visited_${target}")
    if(visited)
        return()
    endif()
    set_property(GLOBAL PROPERTY "ort_static_visited_${target}" TRUE)

    get_target_property(type "${target}" TYPE)
    if(type STREQUAL "STATIC_LIBRARY")
        set_property(GLOBAL APPEND PROPERTY ort_static_targets "${target}")
    endif()
    get_target_property(link "${target}" LINK_LIBRARIES)
    get_target_property(interface "${target}" INTERFACE_LINK_LIBRARIES)
    foreach(dependency IN LISTS link interface)
        string(REGEX REPLACE "^\\$<LINK_ONLY:([^>]+)>$" "\\1" dependency "${dependency}")
        collect_static_libraries("${dependency}")
    endforeach()
endfunction()

collect_static_libraries(onnxruntime)
get_property(libraries GLOBAL PROPERTY ort_static_targets)
if(NOT "onnxruntime_session" IN_LIST libraries)
    message(FATAL_ERROR "The upstream static target did not expose the ONNX Runtime session library")
endif()

set(response "")
foreach(library IN LISTS libraries)
    string(APPEND response "\"$<TARGET_FILE:${library}>\"\n")
endforeach()
file(GENERATE OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/ort-$<CONFIG>.rsp" CONTENT "${response}")

set(archive "${CMAKE_CURRENT_BINARY_DIR}/bundle/onnxruntime.lib")
add_custom_command(
    OUTPUT "${archive}"
    COMMAND "${CMAKE_COMMAND}" -E make_directory "${CMAKE_CURRENT_BINARY_DIR}/bundle"
    COMMAND "${CMAKE_AR}" /NOLOGO "/OUT:${archive}" "@${CMAKE_CURRENT_BINARY_DIR}/ort-$<CONFIG>.rsp"
    DEPENDS ${libraries} "${CMAKE_CURRENT_BINARY_DIR}/ort-$<CONFIG>.rsp"
    VERBATIM
)
add_custom_target(ort_static DEPENDS "${archive}")
