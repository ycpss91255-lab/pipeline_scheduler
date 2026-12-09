cmake_minimum_required(VERSION 3.8)
# line comment
project(x)
set(A "value # in string")
set(B [[bracket # arg]])
#[[ bracket
comment ]]
find_package(ament_cmake REQUIRED) # trailing
