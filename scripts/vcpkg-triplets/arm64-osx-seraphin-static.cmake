# BORRADOR SIN PROBAR: ver plan Fase 9, macOS aplazado (lo usan los borradores de scripts/mac/).
# macOS Apple Silicon, bibliotecas ESTATICAS: Tesseract (un solo ejecutable con Leptonica, libtiff,
# libpng, libjpeg-turbo y zlib dentro) y la libjpeg-turbo que se enlaza en qpdf. Como el triplete
# `arm64-osx` de vcpkg, pero con el minimo de la app (macOS 13) y solo Release.
# El ejecutable resultante solo depende de bibliotecas del sistema (/usr/lib, /System).
set(VCPKG_TARGET_ARCHITECTURE arm64)
set(VCPKG_CRT_LINKAGE dynamic)
set(VCPKG_LIBRARY_LINKAGE static)
set(VCPKG_CMAKE_SYSTEM_NAME Darwin)
set(VCPKG_OSX_ARCHITECTURES arm64)
set(VCPKG_OSX_DEPLOYMENT_TARGET 13.0)
set(VCPKG_BUILD_TYPE release)
