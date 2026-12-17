// haptic(pattern): 0 generic, 1 alignment, 2 level change, on the Force Touch trackpad under a finger. Node-API only, so one
// build serves any Electron. Called on Electron's main thread, which is AppKit's.
#import <AppKit/AppKit.h>
#include <node_api.h>

static napi_value haptic(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  int32_t pattern = 0;
  napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr);
  if (argc < 1 || napi_get_value_int32(env, argv[0], &pattern) != napi_ok || pattern < 0 || pattern > 2) return nullptr;
  [[NSHapticFeedbackManager defaultPerformer] performFeedbackPattern:(NSHapticFeedbackPattern)pattern
                                                     performanceTime:NSHapticFeedbackPerformanceTimeNow];
  return nullptr;
}

NAPI_MODULE_INIT() {
  napi_value fn;
  napi_create_function(env, "haptic", NAPI_AUTO_LENGTH, haptic, nullptr, &fn);
  napi_set_named_property(env, exports, "haptic", fn);
  return exports;
}
