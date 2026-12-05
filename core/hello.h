#ifndef HARNESS_CORE_HELLO_H_
#define HARNESS_CORE_HELLO_H_

#include <string>

namespace harness {

// Returns a greeting for `name`, or a generic greeting when `name` is empty.
std::string Greeting(const std::string& name);

}  // namespace harness

#endif  // HARNESS_CORE_HELLO_H_
