package dev.exact.core

import java.io.DataInputStream
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

fun same(field: String, expected: Long, actual: Long) {
    check(expected == actual) { "$field: expected $expected, found $actual" }
}

fun bytes(length: Int): ByteBuffer = ByteBuffer.allocateDirect(length).order(ByteOrder.LITTLE_ENDIAN)

fun revision(catalogue: SceneReader.Catalogue): SceneReader {
    val header = bytes(SceneHeader.LENT_EXTENT)
    header.putInt(SceneHeader.OFFSET_SCHEMA, SCENE_SCHEMA_VERSION)
    return catalogue.revision(header.asReadOnlyBuffer())
}

fun headerChecks(catalogue: SceneReader.Catalogue) {
    val short = bytes(SceneHeader.LENT_EXTENT - 1)
    short.putInt(SceneHeader.OFFSET_SCHEMA, SCENE_SCHEMA_VERSION)
    val wrongExtent = short.asReadOnlyBuffer()
    val extentError = runCatching { catalogue.revision(wrongExtent) }.exceptionOrNull()
    check(extentError is IllegalArgumentException && extentError.message!!.contains("header length"))
    check(wrongExtent.order() == ByteOrder.BIG_ENDIAN)
    short.putInt(SceneHeader.OFFSET_SCHEMA, SCENE_SCHEMA_VERSION + 1)
    val wrongSchema = short.asReadOnlyBuffer()
    val schemaError = runCatching { catalogue.revision(wrongSchema) }.exceptionOrNull()
    check(schemaError is IllegalArgumentException && schemaError.message!!.contains("schema version mismatch"))
    check(wrongSchema.order() == ByteOrder.BIG_ENDIAN)
    val valid = bytes(SceneHeader.LENT_EXTENT)
    valid.putInt(SceneHeader.OFFSET_SCHEMA, SCENE_SCHEMA_VERSION)
    valid.putInt(SceneHeader.OFFSET_ROOTS, 5)
    same("loaned Header.roots", 5, SceneHeader.roots(catalogue.revision(valid).header, 0).toLong())
    val absent = runCatching { SceneHeader.session(catalogue.revision(valid).header, 1 shl 28) }.exceptionOrNull()
    check(absent is ArithmeticException) { "an out-of-range row must not alias the first row" }
}

fun extentChecks(reader: SceneReader) {
    val malformed = bytes(SceneNode.STRIDE + Int.SIZE_BYTES).asReadOnlyBuffer()
    val error = runCatching { SceneNode.range(reader, malformed) }.exceptionOrNull()
    check(error is IllegalArgumentException && error.message!!.contains("whole number")) {
        "a partial Node row was admitted"
    }
    check(malformed.order() == ByteOrder.BIG_ENDIAN)
    val full = SceneNode.range(reader, bytes(SceneNode.STRIDE))
    check(runCatching { SceneNode.node(full, 1) }.exceptionOrNull() is IndexOutOfBoundsException)
}

fun unsignedChecks(reader: SceneReader) {
    val nodes = bytes(2 * SceneNode.STRIDE)
    nodes.putInt(SceneNode.OFFSET_GENERATION, Int.MAX_VALUE)
    nodes.putInt(SceneNode.STRIDE + SceneNode.OFFSET_GENERATION, Int.MIN_VALUE)
    val range = SceneNode.range(reader, nodes)
    check(SceneNode.generation(range, 1) > SceneNode.generation(range, 0)) {
        "the new generation crossed the unsigned high bit"
    }
    same("maximum generation before high bit", 0x7fff_ffffL, SceneNode.generation(range, 0).toLong())
    same("first generation after high bit", 0x8000_0000L, SceneNode.generation(range, 1).toLong())
    val entries = bytes(2 * SceneEntry.STRIDE)
    entries.putLong(SceneEntry.OFFSET_VISIT, Long.MAX_VALUE)
    entries.putLong(SceneEntry.STRIDE + SceneEntry.OFFSET_VISIT, Long.MIN_VALUE)
    val visits = SceneEntry.range(reader, entries)
    check(SceneEntry.visit(visits, 1) > SceneEntry.visit(visits, 0)) { "visit order crossed the unsigned high bit" }
    val ranks = bytes(2 * ScenePaintOrder.STRIDE)
    ranks.putLong(ScenePaintOrder.OFFSET_RANK, 1L)
    ranks.putLong(ScenePaintOrder.STRIDE + ScenePaintOrder.OFFSET_RANK, -1L)
    val order = ScenePaintOrder.range(reader, ranks)
    check(ScenePaintOrder.rank(order, 1) < ScenePaintOrder.rank(order, 0)) { "ranks are signed" }
}

fun main(args: Array<String>) {
    System.load(args[0])
    if (args[1] == "mismatch") {
        val error = runCatching { SceneReader.Catalogue.connect() }.exceptionOrNull()
        check(error is IllegalArgumentException &&
            error.message == "Scene catalogue fingerprint mismatch: expected ${SCENE_CATALOGUE_FINGERPRINT.toString(16).padStart(16, '0')}, found ${args[2]}") {
            "catalogue mismatch was not refused: $error"
        }
        println(error.message)
        return
    }
    val catalogue = SceneReader.Catalogue.connect()
    val reader = revision(catalogue)
    when (args[1]) {
        "header" -> headerChecks(catalogue)
        "extent" -> extentChecks(reader)
        "unsigned" -> unsignedChecks(reader)
        "tier" -> tierChecks(reader, args[2].toInt())
        "records" -> records(reader, args)
        else -> error("unknown test")
    }
}
