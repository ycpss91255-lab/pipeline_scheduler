uint8 ONCE=1
uint8 CONTINUOUS=2
uint8 STOP=3

string request_id
string step
uint8 mode
diagnostic_msgs/KeyValue[] params
uint32 timeout_ms
string[] skipped_inputs
