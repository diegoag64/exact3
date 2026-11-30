// Closed-form controls for the independent geometry used by the replay.
#include "crosspoint.hpp"
#include <cstdlib>
#include <iostream>
static void check(const char *name, double got, double want) {
    if (!std::isfinite(got) || std::abs(got - want) > 1e-9) {
        std::cerr << name << " " << got << " expected " << want << "\n";
        std::exit(1);
    }
}
int main() {
    // The product rounds to one. A fused subtraction exposes its residual.
    volatile double a = 1. + 0x1p-27, b = 1. - 0x1p-27;
    if (a * b - 1. != 0.) {
        std::cerr << "contracted binary64 multiply-add\n";
        return 1;
    }
    for (int k = 0; k < 8; ++k)
        if ((ring_direction(k) + ring_direction(k + 8)).sq() != 0.) {
            std::cerr << "opposite rim samples differ\n";
            return 1;
        }
    Frame identity{};
    Solid bar{2, {2, .02, .1}, identity}, post{2, {.02, 2, .5}, identity};
    post.f.c = {.5, .5, 0};
    check("crossed bars", polymaxdepth(bar, post, boxes(bar, post), .005), .02);
    Solid ball{0, {.4, 0, 0}, identity}, other = ball;
    other.f.c = {.77, 0, 0};
    check("two balls", pair_margin(ball, other), .03);
    check("skew finite cores", segseg({0, 0, 0}, {1, 0, 0}, {.5, -1, 2}, {.5, 1, 2}), 4);
    check("closest box corner", segbox({2, 2, 0}, {3, 3, 0}, {1, 1, 1}), 2);
    auto patch = make_region({{0, 0, -2}, {-4, 0, 0}, {0, 0, 2}}, {0, 1, 0});
    ball.f.c = {.3, .2, 0};
    check("rounded rim", round_under(ball, patch), std::sqrt(.4 * .4 - .3 * .3) - .2);
    check("finite triangle inside ball", ball.radius() - segregion(ball.f.c, ball.f.c, patch),
          .4 - std::sqrt(.3 * .3 + .2 * .2));
    ball.f.c.x = .41;
    if (std::isfinite(round_under(ball, patch)))
        return 2;
    auto tri1 = Tri{{{-1, 0, -1}, {-1, 0, 1}, {1, 0, 1}}},
         tri2 = Tri{{{-1, 0, -1}, {1, 0, 1}, {1, 0, -1}}};
    if (regions({tri1, tri2}).size() != 1)
        return 3;
    Solid prism{3, {.6, .2, .4}, identity};
    auto p = prism.poly(.01);
    check("prism inward parallel edge", p.pts[0].y, -.19);
    const Pose start{-1, .03125f, 0, 1, 0, 0, 0}, middle{-1, 0, 0, 1, 0, 0, 0},
               end{-1, -.03125f, 0, 1, 0, 0, 0};
    Body mover{0, start, {{0, {.0625, 0, 0}, identity}}};
    std::vector<std::vector<Pose>> path{{start}, {middle}, {end}};
    check("fixed point crosses front", crosspoint(path, {mover}, {patch}).deepest, .03125);
    std::reverse(path.begin(), path.end());
    check("fixed point crosses from rear", crosspoint(path, {mover}, {patch}).deepest, 0.);
    std::cout << "ten closed-form geometry controls and a coplanar union passed\n";
}
