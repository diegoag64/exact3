#include "bridge.h"

#include <hermes/Public/GCConfig.h>
#include <hermes/Public/JSOutOfMemoryError.h>
#include <hermes/Public/RuntimeConfig.h>
#include <hermes/hermes.h>
#include <jsi/jsi.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

using namespace facebook;

namespace {

constexpr size_t kMaxDepth = 64;

void writeErr(char* buf, size_t cap, const std::string& msg) {
  if (!buf || cap == 0) return;
  const size_t n = std::min(cap - 1, msg.size());
  std::memcpy(buf, msg.data(), n);
  buf[n] = '\0';
}

class SliceBuffer final : public jsi::Buffer {
 public:
  SliceBuffer(const uint8_t* data, size_t len) : data_(data, data + len) {}
  size_t size() const override { return data_.size(); }
  const uint8_t* data() const override { return data_.data(); }

 private:
  std::vector<uint8_t> data_;
};

class OwnedMutableBuffer final : public jsi::MutableBuffer {
 public:
  OwnedMutableBuffer(const uint8_t* src, size_t len) : data_(len) {
    if (src && len > 0) std::memcpy(data_.data(), src, len);
  }
  explicit OwnedMutableBuffer(size_t len) : data_(len, 0) {}
  size_t size() const override { return data_.size(); }
  uint8_t* data() override { return data_.data(); }

 private:
  std::vector<uint8_t> data_;
};

class WireReader {
 public:
  WireReader(const uint8_t* data, size_t len) : data_(data), len_(len) {}

  bool readU8(uint8_t& out) {
    if (pos_ + 1 > len_) return false;
    out = data_[pos_++];
    return true;
  }

  bool readU32(uint32_t& out) {
    if (pos_ + 4 > len_) return false;
    out = static_cast<uint32_t>(data_[pos_]) |
          (static_cast<uint32_t>(data_[pos_ + 1]) << 8) |
          (static_cast<uint32_t>(data_[pos_ + 2]) << 16) |
          (static_cast<uint32_t>(data_[pos_ + 3]) << 24);
    pos_ += 4;
    return true;
  }

  bool readF64(double& out) {
    if (pos_ + 8 > len_) return false;
    std::memcpy(&out, data_ + pos_, 8);
    pos_ += 8;
    return true;
  }

  bool readStr(std::string& out) {
    uint32_t n = 0;
    if (!readU32(n) || pos_ + n > len_) return false;
    out.assign(reinterpret_cast<const char*>(data_ + pos_), n);
    pos_ += n;
    return true;
  }

 private:
  const uint8_t* data_;
  size_t len_;
  size_t pos_ = 0;
};

class WireWriter {
 public:
  void pushU8(uint8_t v) { buf_.push_back(v); }
  void pushU32(uint32_t v) {
    buf_.push_back(static_cast<uint8_t>(v & 0xff));
    buf_.push_back(static_cast<uint8_t>((v >> 8) & 0xff));
    buf_.push_back(static_cast<uint8_t>((v >> 16) & 0xff));
    buf_.push_back(static_cast<uint8_t>((v >> 24) & 0xff));
  }
  void pushF64(double v) {
    uint8_t raw[8];
    std::memcpy(raw, &v, 8);
    buf_.insert(buf_.end(), raw, raw + 8);
  }
  void pushStr(const std::string& s) {
    pushU32(static_cast<uint32_t>(s.size()));
    buf_.insert(buf_.end(), s.begin(), s.end());
  }
  void finish(ExactBytesOut* out) const {
    if (!out) return;
    uint8_t* dst = exact_hermes_bytes_alloc(out, buf_.size());
    if (dst && !buf_.empty()) {
      std::memcpy(dst, buf_.data(), buf_.size());
    }
  }

 private:
  std::vector<uint8_t> buf_;
};

jsi::Value decodeWireValue(jsi::Runtime& rt, WireReader& r, size_t depth) {
  if (depth > kMaxDepth) {
    throw jsi::JSError(rt, "argument nests deeper than 64");
  }
  uint8_t tag = 0;
  if (!r.readU8(tag)) {
    throw jsi::JSError(rt, "truncated wire argument");
  }
  switch (tag) {
    case EXACT_WIRE_UNIT:
      return jsi::Value::null();
    case EXACT_WIRE_BOOL: {
      uint8_t b = 0;
      if (!r.readU8(b)) throw jsi::JSError(rt, "truncated bool");
      return jsi::Value(b != 0);
    }
    case EXACT_WIRE_F64: {
      double d = 0.0;
      if (!r.readF64(d)) throw jsi::JSError(rt, "truncated f64");
      return jsi::Value(d);
    }
    case EXACT_WIRE_STR: {
      std::string s;
      if (!r.readStr(s)) throw jsi::JSError(rt, "truncated str");
      return jsi::String::createFromUtf8(rt, s);
    }
    case EXACT_WIRE_ARRAY: {
      uint32_t count = 0;
      if (!r.readU32(count)) throw jsi::JSError(rt, "truncated array");
      jsi::Array arr(rt, count);
      for (uint32_t i = 0; i < count; ++i) {
        arr.setValueAtIndex(rt, i, decodeWireValue(rt, r, depth + 1));
      }
      return arr;
    }
    case EXACT_WIRE_OBJECT: {
      uint32_t count = 0;
      if (!r.readU32(count)) throw jsi::JSError(rt, "truncated object");
      jsi::Object obj(rt);
      for (uint32_t i = 0; i < count; ++i) {
        std::string key;
        if (!r.readStr(key)) throw jsi::JSError(rt, "truncated key");
        obj.setProperty(rt, key.c_str(), decodeWireValue(rt, r, depth + 1));
      }
      return obj;
    }
    default:
      throw jsi::JSError(rt, "unknown wire tag");
  }
}

struct InvalidReply {
  const char* message;
};

void encodeWireValue(jsi::Runtime& rt, const jsi::Value& val, WireWriter& w, size_t depth) {
  if (depth > kMaxDepth) {
    throw InvalidReply{"return value nests deeper than 64"};
  }
  if (val.isUndefined() || val.isNull()) {
    w.pushU8(EXACT_WIRE_UNIT);
    return;
  }
  if (val.isBool()) {
    w.pushU8(EXACT_WIRE_BOOL);
    w.pushU8(val.getBool() ? 1 : 0);
    return;
  }
  if (val.isNumber()) {
    double d = val.getNumber();
    if (!std::isfinite(d)) {
      throw InvalidReply{"non-finite number returned from JS"};
    }
    w.pushU8(EXACT_WIRE_F64);
    w.pushF64(d);
    return;
  }
  if (val.isString()) {
    w.pushU8(EXACT_WIRE_STR);
    w.pushStr(val.getString(rt).utf8(rt));
    return;
  }
  if (val.isObject()) {
    jsi::Object obj = val.getObject(rt);
    if (obj.isArray(rt)) {
      jsi::Array arr = obj.getArray(rt);
      const size_t len = arr.size(rt);
      w.pushU8(EXACT_WIRE_ARRAY);
      w.pushU32(static_cast<uint32_t>(len));
      for (size_t i = 0; i < len; ++i) {
        encodeWireValue(rt, arr.getValueAtIndex(rt, i), w, depth + 1);
      }
      return;
    }
    jsi::Array names = obj.getPropertyNames(rt);
    const size_t len = names.size(rt);
    w.pushU8(EXACT_WIRE_OBJECT);
    w.pushU32(static_cast<uint32_t>(len));
    for (size_t i = 0; i < len; ++i) {
      std::string key = names.getValueAtIndex(rt, i).asString(rt).utf8(rt);
      w.pushStr(key);
      encodeWireValue(rt, obj.getProperty(rt, key.c_str()), w, depth + 1);
    }
    return;
  }
  throw InvalidReply{"unsupported JS return value type"};
}

std::string formatJsValue(jsi::Runtime& rt, const jsi::Value& v) {
  if (v.isString()) return v.getString(rt).utf8(rt);
  if (v.isNull()) return "null";
  if (v.isUndefined()) return "undefined";
  if (v.isObject()) {
    jsi::Object obj = v.getObject(rt);
    auto msg = obj.getProperty(rt, "message");
    auto name = obj.getProperty(rt, "name");
    if (msg.isString()) {
      std::string out;
      if (name.isString()) {
        out = name.getString(rt).utf8(rt) + ": ";
      }
      out += msg.getString(rt).utf8(rt);
      return out;
    }
  }
  try {
    return v.toString(rt).utf8(rt);
  } catch (...) {
    return "JS exception";
  }
}

void installHostHooks(jsi::Runtime& rt, ExactHostCallbacks cbs) {
  auto global = rt.global();

  global.setProperty(
      rt,
      "__exact_console",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_console"),
          2,
          [cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
              -> jsi::Value {
            if (cbs.console_fn && count >= 2) {
              std::string lvl = args[0].toString(r).utf8(r);
              std::string msg = args[1].toString(r).utf8(r);
              cbs.console_fn(
                  cbs.ctx,
                  reinterpret_cast<const uint8_t*>(lvl.data()),
                  lvl.size(),
                  reinterpret_cast<const uint8_t*>(msg.data()),
                  msg.size());
            }
            return jsi::Value::undefined();
          }));

  global.setProperty(
      rt,
      "__exact_random_bytes",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_random_bytes"),
          1,
          [cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
              -> jsi::Value {
            if (!cbs.random_bytes_fn || count < 1 || !args[0].isObject()) {
              throw jsi::JSError(r, "missing Uint8Array");
            }
            jsi::Object view = args[0].getObject(r);
            jsi::Object bufObj = view.getPropertyAsObject(r, "buffer");
            if (!bufObj.isArrayBuffer(r)) {
              throw jsi::JSError(r, "expected ArrayBuffer view");
            }
            jsi::ArrayBuffer ab = bufObj.getArrayBuffer(r);
            if (ab.detached(r)) {
              throw jsi::JSError(r, "detached buffer");
            }
            const size_t off = static_cast<size_t>(view.getProperty(r, "byteOffset").asNumber());
            const size_t len = static_cast<size_t>(view.getProperty(r, "byteLength").asNumber());
            if (off + len > ab.size(r)) {
              throw jsi::JSError(r, "buffer out of bounds");
            }
            char err[256] = {0};
            if (cbs.random_bytes_fn(cbs.ctx, ab.data(r) + off, len, err, sizeof(err)) != 0) {
              throw jsi::JSError(r, err[0] ? err : "random bytes failed");
            }
            return jsi::Value::undefined();
          }));

  global.setProperty(
      rt,
      "__exact_random_uuid",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_random_uuid"),
          0,
          [cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value*, size_t) -> jsi::Value {
            if (!cbs.random_uuid_fn) {
              throw jsi::JSError(r, "crypto unavailable");
            }
            uint8_t out[64] = {0};
            char err[256] = {0};
            int32_t n = cbs.random_uuid_fn(cbs.ctx, out, sizeof(out), err, sizeof(err));
            if (n < 0) {
              throw jsi::JSError(r, err[0] ? err : "randomUUID failed");
            }
            return jsi::String::createFromUtf8(r, out, static_cast<size_t>(n));
          }));

  global.setProperty(
      rt,
      "__exact_sha_digest",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_sha_digest"),
          2,
          [cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
              -> jsi::Value {
            if (!cbs.sha_digest_fn || count < 2 || !args[1].isObject()) {
              throw jsi::JSError(r, "missing digest arguments");
            }
            std::string alg = args[0].toString(r).utf8(r);
            jsi::Object view = args[1].getObject(r);
            jsi::Object bufObj = view.getPropertyAsObject(r, "buffer");
            jsi::ArrayBuffer ab = bufObj.getArrayBuffer(r);
            if (ab.detached(r)) {
              throw jsi::JSError(r, "detached buffer");
            }
            const size_t off = static_cast<size_t>(view.getProperty(r, "byteOffset").asNumber());
            const size_t len = static_cast<size_t>(view.getProperty(r, "byteLength").asNumber());
            if (off + len > ab.size(r)) {
              throw jsi::JSError(r, "buffer out of bounds");
            }
            uint8_t digest[64] = {0};
            char err[256] = {0};
            int32_t n = cbs.sha_digest_fn(
                cbs.ctx,
                reinterpret_cast<const uint8_t*>(alg.data()),
                alg.size(),
                ab.data(r) + off,
                len,
                digest,
                sizeof(digest),
                err,
                sizeof(err));
            if (n < 0) {
              throw jsi::JSError(r, err[0] ? err : "digest failed");
            }
            auto mb = std::make_shared<OwnedMutableBuffer>(digest, static_cast<size_t>(n));
            return r.createArrayBuffer(std::move(mb));
          }));

  global.setProperty(
      rt,
      "__exact_url_parse",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_url_parse"),
          2,
          [cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
              -> jsi::Value {
            if (!cbs.url_parse_fn || count < 2) {
              throw jsi::JSError(r, "missing URL arguments");
            }
            std::string input = args[0].toString(r).utf8(r);
            bool hasBase = !args[1].isNull() && !args[1].isUndefined();
            std::string base = hasBase ? args[1].toString(r).utf8(r) : std::string();
            ExactBytesOut out{nullptr, 0, 0};
            char err[256] = {0};
            int32_t rc = cbs.url_parse_fn(
                cbs.ctx,
                reinterpret_cast<const uint8_t*>(input.data()),
                input.size(),
                reinterpret_cast<const uint8_t*>(base.data()),
                base.size(),
                hasBase,
                &out,
                err,
                sizeof(err));
            if (rc != 0) {
              exact_hermes_bytes_free(&out);
              throw jsi::JSError(r, err[0] ? err : "Invalid URL");
            }
            WireReader reader(out.ptr, out.len);
            jsi::Array arr(r, 9);
            for (size_t i = 0; i < 9; ++i) {
              std::string part;
              if (!reader.readStr(part)) {
                exact_hermes_bytes_free(&out);
                throw jsi::JSError(r, "malformed URL parts");
              }
              arr.setValueAtIndex(r, i, jsi::String::createFromUtf8(r, part));
            }
            exact_hermes_bytes_free(&out);
            return arr;
          }));
}

}  // namespace

struct ExactHermesRt {
  std::unique_ptr<facebook::hermes::HermesRuntime> rt;
  std::unique_ptr<jsi::Function> detach_ab;
  std::atomic<bool> timed_out{false};
};

static int32_t settleAndEncode(
    ExactHermesRt* handle,
    jsi::Value result,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap) {
  auto& rt = *handle->rt;
  // Detect thenable / Promise without relying on non-JSI internals.
  bool isThenable = false;
  if (result.isObject()) {
    jsi::Object obj = result.getObject(rt);
    jsi::Value thenVal = obj.getProperty(rt, "then");
    if (thenVal.isObject() && thenVal.getObject(rt).isFunction(rt)) {
      isThenable = true;
      int state = 0;  // 0 = pending, 1 = fulfilled, 2 = rejected
      jsi::Value settledVal = jsi::Value::undefined();
      auto onFulfilled = jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "onFulfilled"),
          1,
          [&](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count) {
            state = 1;
            settledVal = count > 0 ? jsi::Value(r, args[0]) : jsi::Value::undefined();
            return jsi::Value::undefined();
          });
      auto onRejected = jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "onRejected"),
          1,
          [&](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count) {
            state = 2;
            settledVal = count > 0 ? jsi::Value(r, args[0]) : jsi::Value::undefined();
            return jsi::Value::undefined();
          });
      thenVal.getObject(rt).getFunction(rt).callWithThis(rt, obj, onFulfilled, onRejected);
      rt.drainMicrotasks();
      if (state == 0) {
        writeErr(err_buf, err_cap, "export returned a pending Promise");
        return EXACT_HERMES_UNSETTLED_PROMISE;
      }
      if (state == 2) {
        writeErr(err_buf, err_cap, formatJsValue(rt, settledVal));
        return EXACT_HERMES_JS_ERROR;
      }
      result = std::move(settledVal);
    }
  }
  if (!isThenable) {
    rt.drainMicrotasks();
  }
  WireWriter writer;
  try {
    encodeWireValue(rt, result, writer, 0);
  } catch (const InvalidReply& error) {
    writeErr(err_buf, err_cap, error.message);
    return EXACT_HERMES_BAD_REPLY;
  }
  writer.finish(out_value);
  return EXACT_HERMES_OK;
}

extern "C" {

uint8_t* exact_hermes_bytes_alloc(ExactBytesOut* out, size_t len) {
  if (!out) return nullptr;
  if (len == 0) {
    out->ptr = nullptr;
    out->len = 0;
    out->cap = 0;
    return nullptr;
  }
  uint8_t* ptr = static_cast<uint8_t*>(std::malloc(len));
  out->ptr = ptr;
  out->len = ptr ? len : 0;
  out->cap = ptr ? len : 0;
  return ptr;
}

void exact_hermes_bytes_free(ExactBytesOut* out) {
  if (!out) return;
  if (out->ptr) {
    std::free(out->ptr);
    out->ptr = nullptr;
  }
  out->len = 0;
  out->cap = 0;
}

ExactHermesRt* exact_hermes_create(
    size_t max_heap_bytes,
    bool disable_eval,
    bool enable_detach,
    ExactHostCallbacks callbacks,
    char* err_buf,
    size_t err_cap) {
  std::unique_ptr<facebook::hermes::HermesRuntime> rt;
  try {
    // LLP 1198 D5 prerequisite #1: clamp InitHeapSize so limits under 32 MiB take effect.
    const size_t init_heap = std::min<size_t>(max_heap_bytes, 4u << 20);
    auto gc = ::hermes::vm::GCConfig::Builder()
                  .withInitHeapSize(init_heap)
                  .withMaxHeapSize(max_heap_bytes)
                  .build();
    auto cfg = ::hermes::vm::RuntimeConfig::Builder()
                   .withGCConfig(gc)
                   .withEnableEval(!disable_eval)
                   .withES6BlockScoping(true)
                   .withMicrotaskQueue(true)
                   .withEnableHermesInternal(enable_detach)
                   .withEnableHermesInternalTestMethods(enable_detach)
                   .build();
    rt = facebook::hermes::makeHermesRuntime(cfg);
    if (!rt) {
      writeErr(err_buf, err_cap, "makeHermesRuntime returned null");
      return nullptr;
    }

    auto handle = std::make_unique<ExactHermesRt>();
    if (enable_detach) {
      auto global = rt->global();
      if (global.hasProperty(*rt, "HermesInternal")) {
        auto hiVal = global.getProperty(*rt, "HermesInternal");
        if (hiVal.isObject()) {
          auto hi = hiVal.getObject(*rt);
          if (hi.hasProperty(*rt, "detachArrayBuffer")) {
            handle->detach_ab = std::make_unique<jsi::Function>(
                hi.getPropertyAsFunction(*rt, "detachArrayBuffer"));
          }
        }
      }
    }
    installHostHooks(*rt, callbacks);
    handle->rt = std::move(rt);
    return handle.release();
  } catch (const std::exception& e) {
    writeErr(err_buf, err_cap, e.what());
    return nullptr;
  } catch (...) {
    writeErr(err_buf, err_cap, "unknown exception creating Hermes runtime");
    return nullptr;
  }
}

bool exact_hermes_destroy(ExactHermesRt* rt) {
  if (!rt) return false;
  // Release JSI handles before destroying HermesRuntime.
  rt->detach_ab.reset();
  rt->rt.reset();
  delete rt;
  return true;
}

bool exact_hermes_bytecode_sanity_check(const uint8_t* hbc, size_t len) {
  auto* api = jsi::castInterface<facebook::hermes::IHermesRootAPI>(
      facebook::hermes::makeHermesRootAPI());
  return api && api->hermesBytecodeSanityCheck(hbc, len);
}

void exact_hermes_trigger_timeout(ExactHermesRt* rt) {
  if (!rt || !rt->rt) return;
  rt->timed_out.store(true, std::memory_order_release);
  rt->rt->asyncTriggerTimeout();
}

int32_t exact_hermes_eval_hbc(
    ExactHermesRt* handle,
    const uint8_t* hbc,
    size_t hbc_len,
    const char* source_url,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt) return EXACT_HERMES_INTERNAL_ERROR;
  try {
    handle->rt->evaluateJavaScript(
        std::make_unique<SliceBuffer>(hbc, hbc_len),
        source_url ? source_url : "<module>");
    return EXACT_HERMES_OK;
  } catch (const ::hermes::vm::JSOutOfMemoryError& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_OOM;
  } catch (const jsi::JSError& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, formatJsValue(*handle->rt, e.value()));
    return EXACT_HERMES_JS_ERROR;
  } catch (const std::exception& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_INTERNAL_ERROR;
  }
}

int32_t exact_hermes_run_prelude(
    ExactHermesRt* handle,
    const uint8_t* prelude_hbc,
    size_t prelude_len,
    bool freeze_intrinsics,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt) return EXACT_HERMES_INTERNAL_ERROR;
  try {
    auto& rt = *handle->rt;
    jsi::Value initVal = rt.evaluateJavaScript(
        std::make_unique<SliceBuffer>(prelude_hbc, prelude_len),
        "exact:v1-prelude.js");
    if (!initVal.isObject() || !initVal.getObject(rt).isFunction(rt)) {
      writeErr(err_buf, err_cap, "v1 prelude did not evaluate to initializer function");
      return EXACT_HERMES_INTERNAL_ERROR;
    }
    initVal.getObject(rt).getFunction(rt).call(rt, jsi::Value(freeze_intrinsics));
    return EXACT_HERMES_OK;
  } catch (const ::hermes::vm::JSOutOfMemoryError& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_OOM;
  } catch (const jsi::JSError& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, formatJsValue(*handle->rt, e.value()));
    return EXACT_HERMES_JS_ERROR;
  } catch (const std::exception& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_INTERNAL_ERROR;
  }
}

int32_t exact_hermes_call_export(
    ExactHermesRt* handle,
    const uint8_t* export_name,
    size_t export_name_len,
    const uint8_t* args_wire,
    size_t args_wire_len,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt) return EXACT_HERMES_INTERNAL_ERROR;
  try {
    auto& rt = *handle->rt;
    jsi::Value expObjVal = rt.global().getProperty(rt, "__exact_exports");
    if (!expObjVal.isObject()) {
      return EXACT_HERMES_UNKNOWN_EXPORT;
    }
    jsi::Object expObj = expObjVal.getObject(rt);
    std::string name(reinterpret_cast<const char*>(export_name), export_name_len);
    jsi::Value fnVal = expObj.getProperty(rt, jsi::String::createFromUtf8(rt, name));
    if (!fnVal.isObject() || !fnVal.getObject(rt).isFunction(rt)) {
      return EXACT_HERMES_UNKNOWN_EXPORT;
    }

    WireReader reader(args_wire, args_wire_len);
    uint32_t argc = 0;
    if (!reader.readU32(argc)) {
      writeErr(err_buf, err_cap, "truncated args header");
      return EXACT_HERMES_INTERNAL_ERROR;
    }
    std::vector<jsi::Value> argv;
    argv.reserve(argc);
    for (uint32_t i = 0; i < argc; ++i) {
      argv.push_back(decodeWireValue(rt, reader, 0));
    }

    const jsi::Value* argv_ptr = argv.empty() ? nullptr : argv.data();
    jsi::Value result = fnVal.getObject(rt).getFunction(rt).call(rt, argv_ptr, argv.size());
    return settleAndEncode(handle, std::move(result), out_value, err_buf, err_cap);
  } catch (const ::hermes::vm::JSOutOfMemoryError& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_OOM;
  } catch (const jsi::JSError& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, formatJsValue(*handle->rt, e.value()));
    return EXACT_HERMES_JS_ERROR;
  } catch (const std::exception& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_INTERNAL_ERROR;
  }
}

int32_t exact_hermes_call_with_detached_buffer(
    ExactHermesRt* handle,
    const uint8_t* export_name,
    size_t export_name_len,
    const uint8_t* post_export,
    size_t post_export_len,
    const uint8_t* payload,
    size_t payload_len,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt || !handle->detach_ab) return EXACT_HERMES_INTERNAL_ERROR;
  try {
    auto& rt = *handle->rt;
    jsi::Object expObj = rt.global().getPropertyAsObject(rt, "__exact_exports");
    std::string name(reinterpret_cast<const char*>(export_name), export_name_len);
    jsi::Value fnVal = expObj.getProperty(rt, jsi::String::createFromUtf8(rt, name));
    if (!fnVal.isObject() || !fnVal.getObject(rt).isFunction(rt)) {
      return EXACT_HERMES_UNKNOWN_EXPORT;
    }

    auto mb = std::make_shared<OwnedMutableBuffer>(payload, payload_len);
    jsi::ArrayBuffer ab = rt.createArrayBuffer(std::move(mb));
    jsi::Value abArg(rt, ab);
    jsi::Value result = fnVal.getObject(rt).getFunction(rt).call(rt, abArg);

    // Deterministically detach borrowed pass-through buffer before returning to caller.
    handle->detach_ab->call(rt, jsi::Value(rt, ab));

    if (post_export && post_export_len > 0) {
      std::string postName(reinterpret_cast<const char*>(post_export), post_export_len);
      jsi::Value postVal = expObj.getProperty(rt, jsi::String::createFromUtf8(rt, postName));
      if (!postVal.isObject() || !postVal.getObject(rt).isFunction(rt)) {
        return EXACT_HERMES_UNKNOWN_POST_EXPORT;
      }
      result = postVal.getObject(rt).getFunction(rt).call(rt);
    }

    return settleAndEncode(handle, std::move(result), out_value, err_buf, err_cap);
  } catch (const ::hermes::vm::JSOutOfMemoryError& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_OOM;
  } catch (const jsi::JSError& e) {
    if (handle->timed_out.load(std::memory_order_acquire)) {
      return EXACT_HERMES_TIMEOUT;
    }
    writeErr(err_buf, err_cap, formatJsValue(*handle->rt, e.value()));
    return EXACT_HERMES_JS_ERROR;
  } catch (const std::exception& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_INTERNAL_ERROR;
  }
}

int32_t exact_hermes_push_carrier_buffers(
    ExactHermesRt* handle,
    size_t count,
    size_t chunk_bytes,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt) return EXACT_HERMES_INTERNAL_ERROR;
  try {
    auto& rt = *handle->rt;
    jsi::Array retained(rt, count);
    for (size_t i = 0; i < count; ++i) {
      auto mb = std::make_shared<OwnedMutableBuffer>(chunk_bytes);
      jsi::ArrayBuffer ab = rt.createArrayBuffer(std::move(mb));
      retained.setValueAtIndex(rt, i, jsi::Value(rt, ab));
    }
    rt.global().setProperty(rt, "__carrier_retained", std::move(retained));
    return EXACT_HERMES_OK;
  } catch (const ::hermes::vm::JSOutOfMemoryError& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_OOM;
  } catch (const jsi::JSError& e) {
    writeErr(err_buf, err_cap, formatJsValue(*handle->rt, e.value()));
    return EXACT_HERMES_JS_ERROR;
  } catch (const std::exception& e) {
    writeErr(err_buf, err_cap, e.what());
    return EXACT_HERMES_INTERNAL_ERROR;
  }
}

}  // extern "C"
