# A package is an ordinary .mt file. Names beginning with _ stay inside it.

use "./lib/shapes"
use "std"
use "./lib/shapes" as sh

let box = {w: 3, h: 4}
print(shapes.area(box))
print(shapes.scale(box, 2))
print(shapes.area(shapes.scale(box, 2)))
print(shapes.unit, sh.unit)
print(sh.area(sh.unit))

let r: shapes.Rect = {w: 2, h: 5}
print(shapes.area(r))

print(std.collect(std.counting(1).take(2)))
