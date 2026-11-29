cmake_minimum_required(VERSION 3.22.1)
project(xfspawn C)
add_library(xfspawn SHARED xfspawn.c)
target_link_libraries(xfspawn log)
