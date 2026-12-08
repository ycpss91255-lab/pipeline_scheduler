cmake_minimum_required(VERSION 3.8)
project(pipeline_scheduler_msgs)

find_package(ament_cmake REQUIRED)
find_package(rosidl_default_generators REQUIRED)
find_package(builtin_interfaces REQUIRED)
find_package(diagnostic_msgs REQUIRED)

rosidl_generate_interfaces(${PROJECT_NAME}
  "msg/StepStatus.msg"
  "msg/WiringEntry.msg"
  "msg/Wiring.msg"
  "msg/StepCommand.msg"
  "srv/Run.srv"
  DEPENDENCIES builtin_interfaces diagnostic_msgs
)

ament_export_dependencies(rosidl_default_runtime)
ament_package()
