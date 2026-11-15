# Image storage reference

### Shrink a picked image for upload (`storage.fs.compressImage`)

`storage.fs.compressImage(from, to, {maxDimension, maxBytes, type})` decodes the image
at `from`, scales it so its longer side is at most `maxDimension` pixels, and
writes a JPEG of at most `maxBytes` bytes at `to`, searching JPEG quality the way
Bluesky's composer does (from quality 51 down and up; when 51 and 26 both miss,
the size shrinks by 0.8, at most four sizes). Orientation is applied, and none
of the source's metadata is written (no EXIF, GPS or orientation); transparency
becomes white and the colour is sRGB. With `type: 'image/png'` it writes a PNG
instead, which keeps transparency: PNG has no quality, so it is encoded at the
fitted size and, while over `maxBytes`, the size shrinks by 0.8, at most four
times. It resolves `{path, type, size, width, height}`, `type` the one written
(LLP 1069.002 Amendment A1, A1.11):

```ts
export const grants = 'fs.read app:/tmp\nfs.write app:/tmp';
// files from `change` on an `input type="file"`; posts: 4000 px and 2 MB
await storage.fs.mkdir('app:/tmp/upload');
const out = await storage.fs.compressImage(files[0].path, `app:/tmp/upload/${seed}.jpg`,
  { maxDimension: 4000, maxBytes: 2_000_000 });
const body = await storage.fs.readFile(out.path);
```

Both paths are `app:/` files (`fs.read` on `from`, `fs.write` on `to`); create
`to`'s parent directory first with `storage.fs.mkdir`. `to` is replaced atomically,
and left as it was on any failure. It always re-encodes, so
compare the pick's `size`, `width` and `height` first to skip it. It is one
storage operation in the module's queue; natively it runs off the JS thread. A bad option
(a `type` other than `'image/jpeg'`, the default, or `'image/png'` too)
rejects with a `TypeError`; otherwise a refusal's `code` is `denied`, a
filesystem code, `failed` (a path that is not `app:/`), `too-large` (over 64 MiB,
or a header over 64 Mi pixels, checked before decoding), `undecodable`, `unfit`
(nothing fits `maxBytes`), `timeout` (the search's 20 s, or a native wait that
ran out with nothing written) or `unsupported`. macOS and iOS encode with
ImageIO (an HDR photo is tone-mapped), the web with a canvas (in the page or the
module's worker; JPEG, PNG, GIF, WebP and BMP, never HEIF or AVIF, whose size it
cannot read before decoding), and Android with `ImageDecoder` and `Bitmap`.
Linux and Windows have no image encoder and answer `unsupported`, so
upload the original when it already fits. Under the agent it runs for real with
`--storage <name>`.

`rotate`, `flip` and `crop` edit the picture before the search, with
`transformImage`'s meanings (below), so an avatar cropped from a turned photo
is one call; a crop that misses the picture rejects with `code` `outside`
(LLP 1133.019 D15).

### Save an edit of a photo (`storage.fs.transformImage`)

`storage.fs.transformImage(from, to, options)` decodes the image at `from`
once, makes the edit and encodes it once at `to`, with no search. The order is
fixed: the picture upright (its orientation applied), then `rotate` (degrees
clockwise, about its centre), then `flip` (`'horizontal'` or `'vertical'`, in
the turned frame, so `'horizontal'` mirrors what the person sees), then `crop`
(`{x, y, width, height}` in the turned frame's pixels, clipped to it and its
edges rounded), then the size (`resizeWidth`, `resizeHeight` and
`resizeQuality` as `createImageBitmap` takes them; one side keeps the aspect),
then the encoding (`type` and `quality`, 0 to 1, as `convertToBlob` takes
them; `quality` is 0.9 unsaid). A quarter turn resamples nothing; any other
angle turns the picture into its bounding box, clear where the type keeps
alpha and white in a JPEG. `type` unsaid is the source's where the host writes
it, else JPEG; a type the host does not write rejects with `unsupported`, never
another silently. A `to` with no extension gains the type's.

Unlike `compressImage`, which is for uploads, it keeps what the camera made where
the host can: the source's colour space (a Display P3 photo stays P3), an HDR
photo's gain map (JPEG and HEIC on macOS and iOS), and, by `metadata`, the
source's EXIF, TIFF, GPS, IPTC and XMP with the orientation reset (`'keep'`,
unsaid), the capture's standard tags and the IPTC rights with no GPS, maker
note or XMP (`'no-location'`), or nothing (`'none'`). It resolves `{path, type,
size, width, height, colorSpace, hdr, metadata}`, the last three what was
written (LLP 1133.019 D14, D15):

```ts
export const grants = 'fs.read app:/tmp\nfs.write app:/tmp';
// the editor's angle, and the crop in the turned photo's pixels
const saved = await storage.fs.transformImage(photo, `app:/tmp/edits/${n}`,
  { rotate: edit.angle, crop: edit.crop });
// saved.path ends in.jpg or.heic, the camera's own type
```

Its grants, queue, atomic write and refusals are `compressImage`'s, with
`outside` for a crop that misses and no `unfit`. macOS and iOS encode JPEG, PNG
and HEIC; the web encodes PNG, and JPEG and WebP where the browser does, and a
canvas keeps no metadata, colour space but sRGB or gain map, so there the
record says `colorSpace: 'srgb'`, `hdr: false` and `metadata: 'none'` whatever
was asked. The iOS simulator's ImageIO writes no gain map, so there an HDR
photo is saved as SDR and says `hdr: false`. Android encodes JPEG, PNG and
WebP. It copies source attributes readable by `ExifInterface`, including
embedded EXIF XMP, and, for JPEG sources and output, IPTC and standard external
XMP packets. `no-location` keeps only capture tags and IPTC rights. Unsupported
preservation reports `metadata: 'none'`. This includes
`keep` requests with external PNG/WebP metadata, extended XMP, qualified XMP
orientation or dimensions, unsupported Photoshop resources or multi-picture
JPEGs. Malformed metadata and conversions that cannot carry the retained
segments also report `none`. Linux and Windows answer `unsupported`.
