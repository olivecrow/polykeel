"""Run with sdk/python on PYTHONPATH. Emit a GLB and audit the saved triangles."""
from math import exp, pi, sin
from pathlib import Path
from sys import argv

from polykeel import (Geo, PolykeelSession, Profile, Scene, adaptive_curve,
                      curve_segments, pixel_tolerance)


def sample():
    scene = Scene("Samples")
    tol = pixel_tolerance(.6, 45, 1080)
    path = adaptive_curve(lambda t: (.2*t, .008*sin(4*pi*t), .03), tolerance=tol)
    scene.sweep("arc", Profile.rect(.003, .008), path)
    scene.lathe("cap", [(.017, 0), (.022, .01), (.012, .023)],
                segments=curve_segments(.022, tol)).at(.02, .1, 0)
    rings = [(Profile.circle(.05, 7), 0), (Profile.circle(.08, 24), .055),
             (Profile.circle(.072, 12), .08)]
    scene.loft("band", rings, preserve_samples=True).at(.35, 0, 0)
    scene.box("stud", .01).radial_instances(6, center=[-.12, .12, 0], radius=.045, axis="z")
    surface = Geo.relief((.12, .08), lambda x, y: .004*exp(-((x-.018)**2 + y*y)/.0001),
                         tolerance=.0001, subdivisions=(6, 4))
    scene.part("raised", surface.solidify(.0007, offset=-1)).smooth().at(0, -.25, 0)
    scene.poly_build("tip", [[0,0,0], [.01,0,0], [0,.01,0], [0,0,.01]],
                     [[0,2,1], [0,1,3], [1,2,3], [2,0,3]]).at(0, -.1, 0)
    return scene


if __name__ == "__main__":
    with PolykeelSession() as pk:
        pk.load_inline(sample())
        pk.build()
        pk.load_asset(pk.compile(Path(argv[1]))["geometry_path"])
        report = pk.check_asset()
        print(report["cost"], report["counts"])
        raise SystemExit(0 if report["passed"] else 3)
