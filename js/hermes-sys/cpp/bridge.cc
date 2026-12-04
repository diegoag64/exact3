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
#include <iomanip>
#include <cstring>
#include <memory>
#include <optional>
#include <set>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

using namespace facebook;

namespace {

constexpr size_t kMaxDepth = 64;

#ifdef EXACT_HERMES_WIRE_TEST
#define COUNT_WIRE_WORK(schema, field) \
  if ((schema).work) ++(schema).work->field
#else
#define COUNT_WIRE_WORK(schema, field) ((void)0)
#endif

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

  template <typename T> T schema(bool (WireReader::*read)(T&)) {
    T value{};
    if (!(this->*read)(value)) throw std::runtime_error("truncated wire shape");
    return value;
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

struct WireShape {
  uint8_t tag;
  std::vector<std::string> names;
  std::vector<WireShape*> children;
  std::vector<jsi::PropNameID> ids;
  bool hasRecord = false;
};

struct WireSchema {
  std::vector<WireShape> nodes;
  std::vector<WireShape*> args;
  WireShape* result = nullptr;
  std::optional<jsi::Value> objectPrototype;
#ifdef EXACT_HERMES_WIRE_TEST
  ExactWireWork* work = nullptr;
#endif
#ifdef EXACT_HERMES_DEVELOPMENT
  std::optional<jsi::Function> ownKeys;
#endif

  const std::vector<jsi::PropNameID>& identifiers(jsi::Runtime& rt, WireShape& shape) {
#ifdef EXACT_HERMES_WIRE_TEST
    if (work && work->seed == 2) shape.ids.clear();
#endif
    if (shape.ids.empty()) {
      shape.ids.reserve(shape.names.size());
      for (const auto& name : shape.names) {
        shape.ids.push_back(jsi::PropNameID::forUtf8(rt, name));
        COUNT_WIRE_WORK(*this, identifiers);
      }
    }
    return shape.ids;
  }

  jsi::Array propertyNames(jsi::Runtime& rt, const jsi::Object& obj) {
    COUNT_WIRE_WORK(*this, names);
    return obj.getPropertyNames(rt);
  }

  jsi::Value readProperty(jsi::Runtime& rt, const jsi::Object& obj, const jsi::PropNameID& id) {
    COUNT_WIRE_WORK(*this, reads);
    return obj.getProperty(rt, id);
  }

  void load(jsi::Runtime& rt, WireReader& reader, bool diagnostics) {
    const auto count = reader.schema(&WireReader::readU32);
    nodes.reserve(count);
    auto child = [&] { return &nodes.at(reader.schema(&WireReader::readU32)); };
    for (uint32_t i = 0; i < count; ++i) {
      WireShape shape{reader.schema(&WireReader::readU8), {}, {}, {}};
      if (shape.tag == EXACT_WIRE_RECORD) {
        shape.hasRecord = true;
        const auto fields = reader.schema(&WireReader::readU32);
        std::set<std::string> seen;
        for (uint32_t slot = 0; slot < fields; ++slot) {
          auto name = reader.schema(&WireReader::readStr);
          if (!seen.insert(name).second) throw std::runtime_error("duplicate record field " + name);
          shape.names.push_back(std::move(name));
          shape.children.push_back(child());
        }
      } else if (shape.tag == EXACT_WIRE_ARRAY || shape.tag == EXACT_WIRE_OPTION) {
        shape.children.push_back(child());
        shape.hasRecord = shape.children[0]->hasRecord;
      } else if (shape.tag > EXACT_WIRE_STR) {
        throw std::runtime_error("unknown wire shape tag");
      }
      nodes.push_back(std::move(shape));
    }
    const auto argc = reader.schema(&WireReader::readU32);
    for (uint32_t i = 0; i < argc; ++i) args.push_back(child());
    const auto reply = reader.schema(&WireReader::readU32);
    if (reply != UINT32_MAX) result = &nodes.at(reply);
#ifdef EXACT_HERMES_DEVELOPMENT
    if (diagnostics && result && result->hasRecord) {
      auto reflect = rt.global().getPropertyAsObject(rt, "Reflect");
      ownKeys.emplace(reflect.getPropertyAsFunction(rt, "ownKeys"));
    }
#endif
    if (std::any_of(args.begin(), args.end(), [](const auto* arg) { return arg->hasRecord; })) {
      objectPrototype.emplace(jsi::Object(rt).getPrototype(rt));
    }
  }
};

} // namespace

struct ExactHermesRt {
  ExactHostCallbacks callbacks;
  std::unique_ptr<facebook::hermes::HermesRuntime> rt;
  std::unique_ptr<jsi::Function> detach_ab;
  std::atomic<bool> timed_out{false};
  WireSchema schema;
};

namespace {

jsi::Value decodeWireValue(jsi::Runtime& rt, WireReader& r, size_t depth,
                           WireShape* shape = nullptr, WireSchema* schema = nullptr) {
  if (depth > kMaxDepth) {
    throw jsi::JSError(rt, "argument nests deeper than 64");
  }
  uint8_t tag = 0;
  if (!r.readU8(tag)) {
    throw jsi::JSError(rt, "truncated wire argument");
  }
  while (shape && shape->tag == EXACT_WIRE_OPTION && tag != EXACT_WIRE_UNIT) {
    shape = shape->children[0];
  }
  if (shape && shape->tag != tag && !(tag == EXACT_WIRE_UNIT && shape->tag == EXACT_WIRE_OPTION)) {
    throw jsi::JSError(rt, "wire argument does not match its shape");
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
        auto element = shape ? shape->children[0] : nullptr;
        arr.setValueAtIndex(rt, i, decodeWireValue(rt, r, depth + 1, element, schema));
      }
      return arr;
    }
    case EXACT_WIRE_RECORD: {
      if (!shape || shape->tag != tag) throw jsi::JSError(rt, "missing record shape");
      auto obj = jsi::Object::create(rt, jsi::Value::null());
      const auto& ids = schema->identifiers(rt, *shape);
      for (size_t slot = 0; slot < ids.size(); ++slot) {
        auto value = decodeWireValue(rt, r, depth + 1, shape->children[slot], schema);
        obj.setProperty(rt, ids[slot], std::move(value));
        COUNT_WIRE_WORK(*schema, writes);
      }
      obj.setPrototype(rt, *schema->objectPrototype);
      return obj;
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
  std::string message;
};

std::string fieldPath(const std::string& name) {
  constexpr std::string_view identifier = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$0123456789";
  if (!name.empty() && (name[0] < '0' || name[0] > '9') &&
      name.find_first_not_of(identifier) == std::string::npos) {
    return "." + name;
  }
  std::ostringstream path;
  path << '[' << std::quoted(name) << ']';
  return path.str();
}

struct ReplyWriter : WireWriter {
  ExactHermesRt& handle;
  const uint8_t* replyTags;
#ifdef EXACT_HERMES_DEVELOPMENT
  std::vector<std::pair<jsi::Object, const WireShape*>> records{};
  size_t uninspected = 0;

  void capture(jsi::Object obj, const WireShape& shape) {
    if (!handle.schema.ownKeys) return;
    if (records.size() < 32) {
      records.emplace_back(std::move(obj), &shape);
      COUNT_WIRE_WORK(handle.schema, diagnostic_records);
    } else {
      ++uninspected;
    }
  }

  void diagnose(jsi::Runtime& rt) {
    if (records.empty()) return;
    // ownKeys can call a proxy trap. All declared reads are complete.
    struct Mute {
      ExactHostCallbacks& callbacks;
      ExactHostCallbacks saved;
      ~Mute() { callbacks = saved; }
    } mute{handle.callbacks, std::exchange(handle.callbacks, {})};
    std::string warning = "[warn] ";
    size_t names = 0;
    size_t omitted = 0;
    for (const auto& [obj, shape] : records) {
      try {
        COUNT_WIRE_WORK(handle.schema, diagnostic_scans);
        const auto keys = handle.schema.ownKeys->call(rt, obj).getObject(rt).getArray(rt);
        for (size_t i = 0, len = keys.size(rt); i < len; ++i) {
          const auto key = keys.getValueAtIndex(rt, i);
          COUNT_WIRE_WORK(handle.schema, diagnostic_keys);
          const auto name = key.isSymbol() ? key.getSymbol(rt).toString(rt) : key.getString(rt).utf8(rt);
          if (!key.isSymbol() &&
              std::find(shape->names.begin(), shape->names.end(), name) != shape->names.end()) {
            continue;
          }
          size_t bytes = std::min<size_t>(64, name.size());
          while (bytes < name.size() && (name[bytes] & 0xc0) == 0x80) --bytes;
          // Leave room for both counts and the warning prefix.
          if (names == 16 || warning.size() + bytes + 4 > 896) {
            ++omitted;
            continue;
          }
          warning += names ? ", `" : "undeclared record field `";
          ++names;
          warning.append(name, 0, bytes);
          warning += '`';
        }
      } catch (const jsi::JSError&) {
        if (handle.timed_out.load(std::memory_order_acquire)) break;
      }
    }
    if (handle.timed_out.load(std::memory_order_acquire)) return;
    if (omitted) warning += "; " + std::to_string(omitted) + " more undeclared record fields";
    if (uninspected)
      warning += (names ? "; " : "") + std::to_string(uninspected) + " records not inspected";
    if (names || uninspected) mute.saved.diagnostic_fn(mute.saved.ctx, nullptr, 0,
        reinterpret_cast<const uint8_t*>(warning.data()), warning.size());
  }
#endif
};

uint8_t checkedTag(uint8_t expected, uint8_t actual) {
  if (expected != UINT8_MAX && expected != actual) {
    const char* kinds[] = {"unit", "bool", "number", "string", "list", "object", "record"};
    throw InvalidReply{std::string(": expected ") + kinds[expected]};
  }
  return actual;
}

void encodeWireValue(jsi::Runtime& rt, const jsi::Value& val, ReplyWriter& w, size_t depth,
                     WireShape* shape = nullptr) {
  if (depth > kMaxDepth) {
    throw InvalidReply{": return value nests deeper than 64"};
  }
  auto& schema = w.handle.schema;
  const uint8_t expected = shape ? shape->tag : w.replyTags ? w.replyTags[depth] : UINT8_MAX;
  const bool declared = expected != UINT8_MAX;
  if (expected == EXACT_WIRE_OPTION) {
    if (val.isUndefined() || val.isNull()) w.pushU8(EXACT_WIRE_UNIT);
    else encodeWireValue(rt, val, w, depth + 1, shape ? shape->children[0] : nullptr);
    return;
  }
  if (val.isUndefined() || val.isNull()) {
    w.pushU8(checkedTag(expected, EXACT_WIRE_UNIT));
    return;
  }
  if (val.isBool()) {
    w.pushU8(checkedTag(expected, EXACT_WIRE_BOOL));
    w.pushU8(val.getBool() ? 1 : 0);
    return;
  }
  if (val.isNumber()) {
    w.pushU8(checkedTag(expected, EXACT_WIRE_F64));
    double d = val.getNumber();
    if (!std::isfinite(d)) {
      throw InvalidReply{": non-finite number returned from JS"};
    }
    w.pushF64(d);
    return;
  }
  if (val.isString()) {
    w.pushU8(checkedTag(expected, EXACT_WIRE_STR));
    w.pushStr(val.getString(rt).utf8(rt));
    return;
  }
  if (val.isObject()) {
    jsi::Object obj = val.getObject(rt);
    if (obj.isArray(rt)) {
      w.pushU8(checkedTag(expected, EXACT_WIRE_ARRAY));
      jsi::Array arr = obj.getArray(rt);
      const size_t len = arr.size(rt);
      w.pushU32(static_cast<uint32_t>(len));
      for (size_t i = 0; i < len; ++i) {
        try {
          auto element = shape ? shape->children[0] : nullptr;
          encodeWireValue(rt, arr.getValueAtIndex(rt, i), w, depth + 1, element);
        } catch (InvalidReply& error) {
          if (declared) error.message.insert(0, "[" + std::to_string(i) + "]");
          throw;
        } catch (const jsi::JSError& error) {
          if (!declared) throw;
          throw InvalidReply{"[" + std::to_string(i) + "]: property read threw: " + error.what()};
        }
      }
      return;
    }
    if (declared) {
      w.pushU8(checkedTag(expected, EXACT_WIRE_RECORD));
#ifdef EXACT_HERMES_WIRE_TEST
      if (schema.work && schema.work->seed == 1) schema.propertyNames(rt, obj);
#endif
      const auto& ids = schema.identifiers(rt, *shape);
      for (size_t slot = 0; slot < ids.size(); ++slot) {
        try {
          auto field = shape->children[slot];
#ifdef EXACT_HERMES_WIRE_TEST
          if (schema.work && schema.work->seed == 3 && slot == 0) {
            schema.readProperty(rt, obj, ids[slot]);
          }
#endif
          auto value = schema.readProperty(rt, obj, ids[slot]);
          if (value.isUndefined() && field->tag != EXACT_WIRE_OPTION) {
            throw InvalidReply{": missing required record field"};
          }
          encodeWireValue(rt, value, w, depth + 1, field);
        } catch (InvalidReply& error) {
          error.message.insert(0, fieldPath(shape->names[slot]));
          throw;
        } catch (const jsi::JSError& error) {
          throw InvalidReply{fieldPath(shape->names[slot]) + ": property read threw: " + error.what()};
        }
      }
#ifdef EXACT_HERMES_DEVELOPMENT
      w.capture(std::move(obj), *shape);
#endif
      return;
    }
    jsi::Array names = schema.propertyNames(rt, obj);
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
  if (declared) checkedTag(expected, UINT8_MAX);
  throw InvalidReply{": unsupported JS return value type"};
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

void installHostHooks(jsi::Runtime& rt, const ExactHostCallbacks& cbs) {
  auto global = rt.global();

  global.setProperty(
      rt,
      "__exact_console",
      jsi::Function::createFromHostFunction(
          rt,
          jsi::PropNameID::forAscii(rt, "__exact_console"),
          2,
          [&cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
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
          [&cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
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
          [&cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value*, size_t) -> jsi::Value {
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
          [&cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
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
          [&cbs](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count)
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

static int32_t settleAndEncode(
    ExactHermesRt* handle,
    jsi::Value result,
    const uint8_t* reply_tags,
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
      enum class Status { Pending, Fulfilled, Rejected };
      struct Settlement {
        Status status = Status::Pending;
        jsi::Value value;
      };
      const auto settled = std::make_shared<Settlement>();
      // Retained callbacks cannot keep the settlement value alive after this block.
      const auto callback = [&](const char* name, Status status) {
        return jsi::Function::createFromHostFunction(rt, jsi::PropNameID::forAscii(rt, name), 1,
            [state = std::weak_ptr<Settlement>(settled), status](
                jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count) {
              const auto outcome = state.lock();
              if (outcome && outcome->status == Status::Pending) {
                if (count) outcome->value = jsi::Value(r, args[0]);
                outcome->status = status;
              }
              return jsi::Value::undefined();
            });
      };
      auto onFulfilled = callback("onFulfilled", Status::Fulfilled);
      auto onRejected = callback("onRejected", Status::Rejected);
      thenVal.getObject(rt).getFunction(rt).callWithThis(rt, obj, onFulfilled, onRejected);
      rt.drainMicrotasks();
      if (settled->status == Status::Pending) {
        writeErr(err_buf, err_cap, "export returned a pending Promise");
        return EXACT_HERMES_UNSETTLED_PROMISE;
      }
      if (settled->status == Status::Rejected) {
        writeErr(err_buf, err_cap, formatJsValue(rt, settled->value));
        return EXACT_HERMES_JS_ERROR;
      }
      result = std::move(settled->value);
    }
  }
  if (!isThenable) {
    rt.drainMicrotasks();
  }
  ReplyWriter writer{{}, *handle, reply_tags};
  try {
    encodeWireValue(rt, result, writer, 0, handle->schema.result);
  } catch (const InvalidReply& error) {
    if (handle->timed_out.load(std::memory_order_acquire)) return EXACT_HERMES_TIMEOUT;
    const auto message = handle->schema.result || reply_tags ? "$" + error.message : error.message.substr(2);
    auto* bytes = exact_hermes_bytes_alloc(out_value, message.size());
    if (!bytes) {
      writeErr(err_buf, err_cap, "could not allocate the reply refusal");
      return EXACT_HERMES_INTERNAL_ERROR;
    }
    std::memcpy(bytes, message.data(), message.size());
    return EXACT_HERMES_BAD_REPLY;
  }
#ifdef EXACT_HERMES_DEVELOPMENT
  if (!handle->timed_out.load(std::memory_order_acquire)) writer.diagnose(rt);
#endif
  if (handle->timed_out.load(std::memory_order_acquire)) return EXACT_HERMES_TIMEOUT;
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
    const uint8_t* shapes,
    size_t shapes_len,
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
    if (shapes_len) {
      WireReader reader(shapes, shapes_len);
      handle->schema.load(*rt, reader, callbacks.diagnostic_fn != nullptr);
    }
    handle->callbacks = callbacks;
    handle->rt = std::move(rt);
    installHostHooks(*handle->rt, handle->callbacks);
    return handle.release();
  } catch (const std::exception& e) {
    writeErr(err_buf, err_cap, e.what());
    return nullptr;
  } catch (...) {
    writeErr(err_buf, err_cap, "unknown exception creating Hermes runtime");
    return nullptr;
  }
}

#ifdef EXACT_HERMES_WIRE_TEST
void exact_hermes_test_wire(ExactHermesRt* rt, ExactWireWork* work) {
  rt->schema.work = work;
  work->schema_rows = rt->schema.nodes.size();
  work->intrinsics = size_t(rt->schema.objectPrototype.has_value()) +
      size_t(rt->schema.ownKeys.has_value());
}
#endif

bool exact_hermes_destroy(ExactHermesRt* rt) {
  if (!rt) return false;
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
    const uint8_t* reply_tags,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap) {
  if (!handle || !handle->rt) return EXACT_HERMES_INTERNAL_ERROR;
  if (reply_tags && std::find(reply_tags, reply_tags + kMaxDepth + 1, EXACT_WIRE_RECORD)
          != reply_tags + kMaxDepth + 1) {
    writeErr(err_buf, err_cap, "reply tags cannot declare a record; register a wire schema");
    return EXACT_HERMES_INTERNAL_ERROR;
  }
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
      auto& schema = handle->schema;
      auto shape = i < schema.args.size() ? schema.args[i] : nullptr;
      argv.push_back(decodeWireValue(rt, reader, 0, shape, &schema));
    }

    const jsi::Value* argv_ptr = argv.empty() ? nullptr : argv.data();
    jsi::Value result = fnVal.getObject(rt).getFunction(rt).call(rt, argv_ptr, argv.size());
    return settleAndEncode(handle, std::move(result), reply_tags, out_value, err_buf, err_cap);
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

    return settleAndEncode(handle, std::move(result), nullptr, out_value, err_buf, err_cap);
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
