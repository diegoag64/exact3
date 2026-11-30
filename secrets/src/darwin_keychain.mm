// Apple Keychain backend for exact-secrets (LLP 1198 D2; LLP 1172.009 E5).
// Uses public Security.framework APIs only: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly.
// Distinguishes errSecItemNotFound (1), errSecInteractionNotAllowed (-2, pre-first-unlock /
// locked keychain), and other errors (-1).

#import <Foundation/Foundation.h>
#import <Security/Security.h>
#include <TargetConditionals.h>

#include <cstdlib>
#include <cstring>

namespace {

char *dup_utf8(NSString *value) {
  if (value == nil) return nullptr;
  const char *raw = [value UTF8String];
  if (raw == nullptr) return nullptr;
  size_t len = std::strlen(raw);
  char *out = static_cast<char *>(std::malloc(len + 1));
  if (out != nullptr) std::memcpy(out, raw, len + 1);
  return out;
}

char *status_message(OSStatus status) {
  CFStringRef message = SecCopyErrorMessageString(status, nullptr);
  NSString *text = message != nullptr ? (__bridge_transfer NSString *)message : nil;
  if (text == nil) {
    text = [NSString stringWithFormat:@"OSStatus %d", static_cast<int>(status)];
  }
  return dup_utf8(text);
}

NSMutableDictionary *query_for(const char *service, const char *name) {
  NSMutableDictionary *query = [NSMutableDictionary dictionary];
  query[(__bridge id)kSecClass] = (__bridge id)kSecClassGenericPassword;
  query[(__bridge id)kSecAttrService] = [NSString stringWithUTF8String:service];
  query[(__bridge id)kSecAttrAccount] = [NSString stringWithUTF8String:name];
  NSBundle *bundle = [NSBundle mainBundle];
  NSString *owner = [bundle objectForInfoDictionaryKey:@"ExactAppIdentifier"];
  NSString *group = [bundle objectForInfoDictionaryKey:@"ExactKeychainAccessGroup"];
  if (group.length && [owner isEqualToString:query[(__bridge id)kSecAttrService]]) {
    query[(__bridge id)kSecAttrAccessGroup] = group;
#if TARGET_OS_OSX
    query[(__bridge id)kSecUseDataProtectionKeychain] = @YES;
#endif
  }
  return query;
}

int classify_error(OSStatus status, char **out_error) {
  *out_error = status_message(status);
  if (status == errSecInteractionNotAllowed) return -2;
  return -1;
}

}  // namespace

extern "C" {

int exact_darwin_keychain_get(const char *service, const char *name,
                              unsigned char **out_value, size_t *out_len,
                              char **out_error) {
  @autoreleasepool {
    *out_value = nullptr;
    *out_len = 0;
    *out_error = nullptr;
    NSMutableDictionary *query = query_for(service, name);
    query[(__bridge id)kSecReturnData] = @YES;
    query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
    CFTypeRef result = nullptr;
    OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
    if (status == errSecItemNotFound) return 1;
    if (status != errSecSuccess) return classify_error(status, out_error);
    NSData *data = (__bridge_transfer NSData *)result;
    unsigned char *bytes = static_cast<unsigned char *>(std::malloc(data.length + 1));
    if (bytes == nullptr) {
      *out_error = dup_utf8(@"out of memory");
      return -1;
    }
    if (data.length > 0) std::memcpy(bytes, data.bytes, data.length);
    *out_value = bytes;
    *out_len = data.length;
    return 0;
  }
}

int exact_darwin_keychain_set(const char *service, const char *name,
                              const unsigned char *value, size_t len,
                              char **out_error) {
  @autoreleasepool {
    *out_error = nullptr;
    NSData *data = [NSData dataWithBytes:value length:len];
    NSMutableDictionary *query = query_for(service, name);
    NSDictionary *update = @{(__bridge id)kSecValueData : data};
    OSStatus status = SecItemUpdate((__bridge CFDictionaryRef)query,
                                    (__bridge CFDictionaryRef)update);
    if (status == errSecItemNotFound) {
      NSMutableDictionary *item = query_for(service, name);
      item[(__bridge id)kSecValueData] = data;
#if TARGET_OS_OSX
      if (item[(__bridge id)kSecUseDataProtectionKeychain])
#endif
      item[(__bridge id)kSecAttrAccessible] =
          (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
      status = SecItemAdd((__bridge CFDictionaryRef)item, nullptr);
    }
    if (status != errSecSuccess) return classify_error(status, out_error);
    return 0;
  }
}

int exact_darwin_keychain_forget(const char *service, const char *name,
                                 char **out_error) {
  @autoreleasepool {
    *out_error = nullptr;
    OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query_for(service, name));
    if (status != errSecSuccess && status != errSecItemNotFound) {
      return classify_error(status, out_error);
    }
    return 0;
  }
}

void exact_darwin_keychain_free(void *ptr) { std::free(ptr); }

}  // extern "C"
