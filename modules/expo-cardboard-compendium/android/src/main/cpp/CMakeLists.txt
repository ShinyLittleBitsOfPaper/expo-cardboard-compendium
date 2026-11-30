cmake_minimum_required(VERSION 3.18)
project(coqe_jni C)
set(COQE_SO ${CMAKE_SOURCE_DIR}/../jniLibs/${ANDROID_ABI}/libcoqe.so)
if(NOT EXISTS ${COQE_SO})
  message(FATAL_ERROR "libcoqe.so missing for ABI ${ANDROID_ABI} (${COQE_SO}); build it with scripts/build-native.sh android")
endif()
add_library(coqe SHARED IMPORTED)
set_target_properties(coqe PROPERTIES IMPORTED_LOCATION ${COQE_SO})
# The Rust cdylib has no SONAME. Without this, CMake records the build machine's absolute path to the
# file as libcoqe_jni.so's DT_NEEDED entry and dlopen fails on the device ("library /home/.../libcoqe.so not found").
set_target_properties(coqe PROPERTIES IMPORTED_NO_SONAME TRUE)
add_library(coqe_jni SHARED coqe_jni.c)
target_link_libraries(coqe_jni coqe)
# 16 KB page-size devices (Android 15+): LOAD segments must be 16 KB aligned. Older NDKs default to 4 KB, which Android's
# compatibility check reported as "libcoqe_jni.so : LOAD segment not aligned". Explicit so it does not depend on the NDK version.
target_link_options(coqe_jni PRIVATE "-Wl,-z,max-page-size=16384")
