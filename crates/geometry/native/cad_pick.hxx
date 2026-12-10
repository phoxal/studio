// Query exact, transient selection witnesses from one posed B-rep.
#pragma once

#include "cad_references.hxx"

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepLProp_SLProps.hxx>
#include <BRep_Tool.hxx>
#include <BRepTools.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <Geom_BSplineCurve.hxx>
#include <IntCurvesFace_ShapeIntersector.hxx>
#include <TopAbs_State.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Wire.hxx>
#include <gp_Circ.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Lin.hxx>

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <ostream>
#include <iomanip>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace phoxal::cad {
struct PickRay {
    gp_Lin line;
    double distance;
    double tolerance;
};

inline void pick_point(std::ostream& output, const gp_Pnt& point) {
    output << '[' << point.X() / 1000. << ',' << point.Y() / 1000. << ',' << point.Z() / 1000. << ']';
}

inline void pick_direction(std::ostream& output, const gp_Dir& direction) {
    output << '[' << direction.X() << ',' << direction.Y() << ',' << direction.Z() << ']';
}

inline void pick_axis(std::ostream& output, const gp_Pnt& origin, const gp_Dir& direction) {
    output << ",\"axis\":{\"origin_m\":";
    pick_point(output, origin);
    output << ",\"direction\":";
    pick_direction(output, direction);
    output << '}';
}

inline std::optional<gp_Dir> face_normal(const TopoDS_Face& face, const BRepAdaptor_Surface& surface,
                                         double u, double v, double tolerance) {
    BRepLProp_SLProps properties(surface, u, v, 1, tolerance);
    if (!properties.IsNormalDefined()) {
        return std::nullopt;
    }
    auto normal = properties.Normal();
    if (face.Orientation() == TopAbs_REVERSED) {
        normal.Reverse();
    }
    return normal;
}

inline const char* surface_name(GeomAbs_SurfaceType surface) {
    switch (surface) {
    case GeomAbs_Plane: return "plane";
    case GeomAbs_Cylinder: return "cylinder";
    case GeomAbs_Cone: return "cone";
    case GeomAbs_Sphere: return "sphere";
    case GeomAbs_Torus: return "torus";
    default: return "other";
    }
}

inline void pick_face_boundary(std::ostream& output, const TopoDS_Face& face);

inline bool write_planar_edge(std::ostream& output, const TopoDS_Edge& edge, int& count) {
    if (BRep_Tool::Degenerated(edge)) {
        return false;
    }
    const BRepAdaptor_Curve curve(edge);
    const auto type = curve.GetType();
    const bool circle = type == GeomAbs_Circle;
    const bool line = type == GeomAbs_Line ||
        ((type == GeomAbs_BezierCurve || type == GeomAbs_BSplineCurve) && curve.Degree() == 1);
    if (!line && !circle) {
        return false;
    }
    const double start = curve.FirstParameter();
    const double end = curve.LastParameter();
    if (!std::isfinite(start) || !std::isfinite(end) || end <= start) {
        return false;
    }
    std::vector<double> breaks{start};
    if (circle && BRep_Tool::IsClosed(edge)) {
        breaks.push_back((start + end) / 2.);
    } else if (type == GeomAbs_BSplineCurve) {
        // A degree-one span traces a line, including rational spans.
        const auto spline = curve.BSpline();
        for (int knot = 1; knot <= spline->NbKnots(); ++knot) {
            const auto parameter = spline->Knot(knot);
            if (parameter > start && parameter < end) {
                breaks.push_back(parameter);
                if (count + breaks.size() > 64) {
                    return false;
                }
            }
        }
    }
    breaks.push_back(end);
    if (edge.Orientation() == TopAbs_REVERSED) {
        std::reverse(breaks.begin(), breaks.end());
    }
    for (std::size_t part = 1; part < breaks.size(); ++part) {
        if (count++ != 0) {
            output << ',';
        }
        const double a = breaks[part - 1];
        const double b = breaks[part];
        output << '[';
        pick_point(output, curve.Value(a));
        if (circle) {
            output << ',';
            pick_point(output, curve.Value((a + b) / 2.));
        }
        output << ',';
        pick_point(output, curve.Value(b));
        output << ']';
    }
    if (count > 64) {
        return false;
    }
    return true;
}

// Emit an outer wire followed by any holes, only when every edge is exactly representable.
inline void pick_face_outline(std::ostream& output, const TopoDS_Face& face) {
    std::ostringstream outline;
    outline.imbue(std::locale::classic());
    outline << std::setprecision(17);
    try {
        const auto outer = BRepTools::OuterWire(face);
        if (outer.IsNull()) {
            output << "[]";
            return;
        }
        std::vector<TopoDS_Wire> wires{outer};
        for (TopExp_Explorer explorer(face, TopAbs_WIRE); explorer.More(); explorer.Next()) {
            const auto wire = TopoDS::Wire(explorer.Current());
            if (!wire.IsSame(outer)) {
                wires.push_back(wire);
            }
        }
        if (wires.size() > 17) {
            output << "[]";
            return;
        }
        outline << '[';
        for (std::size_t index = 0; index < wires.size(); ++index) {
            if (index != 0) {
                outline << ',';
            }
            outline << '[';
            int count = 0;
            for (BRepTools_WireExplorer edges(wires[index], face); edges.More(); edges.Next()) {
                if (!write_planar_edge(outline, edges.Current(), count)) {
                    output << "[]";
                    return;
                }
            }
            if (count < 2) {
                output << "[]";
                return;
            }
            outline << ']';
        }
        outline << ']';
    } catch (const Standard_Failure&) {
        output << "[]";
        return;
    }
    output << outline.str();
}

inline void pick_face(std::ostream& output, const IntCurvesFace_ShapeIntersector& hits, int first,
                       double tolerance, bool with_boundary) {
    const auto& face = hits.Face(first);
    const BRepAdaptor_Surface surface(face);
    const auto normal = face_normal(face, surface, hits.UParameter(first), hits.VParameter(first), tolerance);
    output << "{\"kind\":\"face\",\"surface\":\"" << surface_name(surface.GetType())
           << "\",\"distance_m\":" << hits.WParameter(first) / 1000. << ",\"point_m\":";
    pick_point(output, hits.Pnt(first));
    output << ",\"normal\":";
    if (normal) {
        pick_direction(output, *normal);
    } else {
        output << "null";
    }
    if (with_boundary) {
        output << ",\"boundary_m\":";
        pick_face_boundary(output, face);
        output << ",\"outline_m\":";
        pick_face_outline(output, face);
    }
    if (surface.GetType() == GeomAbs_Cylinder) {
        const auto axis = surface.Cylinder().Axis();
        const gp_Vec along(axis.Direction());
        const auto offset = gp_Vec(axis.Location(), hits.Pnt(first)).Dot(along);
        pick_axis(output, axis.Location().Translated(along * offset), axis.Direction());
    }
    output << '}';
}

inline bool planar_interior(const IntCurvesFace_ShapeIntersector& hits, int first) {
    return hits.State(first) == TopAbs_IN &&
        BRepAdaptor_Surface(hits.Face(first)).GetType() == GeomAbs_Plane;
}

inline bool unique_nearest_face(const IntCurvesFace_ShapeIntersector& hits, int first,
                                double tolerance) {
    const auto& face = hits.Face(first);
    const auto distance = hits.WParameter(first);
    for (int i = 1; i <= hits.NbPnt(); ++i) {
        if (std::abs(hits.WParameter(i) - distance) <= tolerance && !hits.Face(i).IsEqual(face)) {
            return false;
        }
    }
    return true;
}

inline bool unique_planar_interior(const IntCurvesFace_ShapeIntersector& hits, int first,
                                   double tolerance) {
    return planar_interior(hits, first) && unique_nearest_face(hits, first, tolerance);
}

struct EdgeHit {
    TopoDS_Edge edge;
    gp_Pnt witness;
    double distance;
};

inline std::optional<EdgeHit> nearest_edge(const IntCurvesFace_ShapeIntersector& hits, int first,
                                          const PickRay& ray, double tolerance) {
    const double distance = hits.WParameter(first);
    const auto vertex = BRepBuilderAPI_MakeVertex(hits.Pnt(first)).Vertex();
    TopTools_IndexedMapOfShape examined;
    double nearest = std::numeric_limits<double>::infinity();
    double next = nearest;
    std::optional<EdgeHit> selected;
    for (int i = 1; i <= hits.NbPnt(); ++i) {
        if (std::abs(hits.WParameter(i) - distance) > tolerance) {
            continue;
        }
        const auto& face = hits.Face(i);
        for (TopExp_Explorer edges(face, TopAbs_EDGE); edges.More(); edges.Next()) {
            const auto edge = TopoDS::Edge(edges.Current());
            if (BRep_Tool::Degenerated(edge) || BRep_Tool::IsClosed(edge, face) || examined.Contains(edge)) {
                continue;
            }
            examined.Add(edge);
            const BRepExtrema_DistShapeShape proximity(vertex, edge);
            if (!proximity.IsDone() || proximity.NbSolution() < 1 || proximity.Value() > ray.tolerance) {
                continue;
            }
            const auto offset = proximity.Value();
            if (offset < nearest) {
                next = nearest;
                nearest = offset;
                selected = EdgeHit{edge, proximity.PointOnShape2(1), distance};
            } else {
                next = std::min(next, offset);
            }
        }
    }
    if (!selected || next - nearest <= tolerance) {
        return std::nullopt;
    }
    return selected;
}

inline void pick_edge(std::ostream& output, const IntCurvesFace_ShapeIntersector& hits, int first,
                       const PickRay& ray, double tolerance) {
    const auto hit = nearest_edge(hits, first, ray, tolerance);
    if (!hit) {
        output << "null";
        return;
    }
    const BRepAdaptor_Curve curve(hit->edge);
    const auto type = curve.GetType();
    const auto curve_name = type == GeomAbs_Line ? "line" : type == GeomAbs_Circle ? "circle" : "other";
    output << "{\"kind\":\"edge\",\"curve\":\"" << curve_name
           << "\",\"distance_m\":" << hit->distance / 1000. << ",\"point_m\":";
    pick_point(output, hit->witness);
    if (type == GeomAbs_Line) {
        pick_axis(output, hit->witness, curve.Line().Direction());
    } else if (type == GeomAbs_Circle) {
        const auto circle = curve.Circle();
        pick_axis(output, circle.Location(), circle.Axis().Direction());
    }
    output << '}';
}

inline void pick_vertex(std::ostream& output, const IntCurvesFace_ShapeIntersector& hits, int first,
                        const PickRay& ray, double tolerance) {
    const double distance = hits.WParameter(first);
    TopTools_IndexedMapOfShape vertices;
    for (int i = 1; i <= hits.NbPnt(); ++i) {
        if (std::abs(hits.WParameter(i) - distance) <= tolerance) {
            TopExp::MapShapes(hits.Face(i), TopAbs_VERTEX, vertices);
        }
    }
    double nearest = std::numeric_limits<double>::infinity();
    double next = nearest;
    std::optional<gp_Pnt> selected;
    for (int i = 1; i <= vertices.Extent(); ++i) {
        const auto point = BRep_Tool::Pnt(TopoDS::Vertex(vertices(i)));
        const auto offset = point.Distance(hits.Pnt(first));
        if (offset > ray.tolerance || (selected && point.Distance(*selected) <= tolerance)) {
            continue;
        }
        if (offset < nearest) {
            next = nearest;
            nearest = offset;
            selected = point;
        } else {
            next = std::min(next, offset);
        }
    }
    if (!selected) {
        output << "null";
    } else if (next - nearest <= tolerance) {
        output << "{\"kind\":\"ambiguous_vertex\",\"distance_m\":" << distance / 1000. << '}';
    } else {
        output << "{\"kind\":\"vertex\",\"distance_m\":" << distance / 1000. << ",\"point_m\":";
        pick_point(output, *selected);
        output << '}';
    }
}

struct BoreOpening {
    gp_Pnt center;
    gp_Dir outward;
    double radius;
    double span;
    double distance;
    double from_center;
    int owner;
};

inline bool is_bore_wall(const TopoDS_Face& face, const gp_Circ& rim, const gp_Dir& outward,
                          double tolerance) {
    const BRepAdaptor_Surface surface(face);
    if (surface.GetType() != GeomAbs_Cylinder) {
        return false;
    }
    const auto cylinder = surface.Cylinder();
    if (std::abs(cylinder.Radius() - rim.Radius()) > tolerance ||
        gp_Vec(cylinder.Axis().Direction()).CrossMagnitude(gp_Vec(outward)) > 1e-8 ||
        gp_Lin(cylinder.Axis()).Distance(rim.Location()) > tolerance) {
        return false;
    }
    const double u = (surface.FirstUParameter() + surface.LastUParameter()) / 2.;
    const double v = (surface.FirstVParameter() + surface.LastVParameter()) / 2.;
    const auto middle = cylinder.Axis().Location().Translated(gp_Vec(cylinder.Axis().Direction()) * v);
    // A blind-hole floor faces toward the wall instead of away from it.
    if (gp_Vec(rim.Location(), middle).Dot(gp_Vec(outward)) >= -tolerance) {
        return false;
    }
    const auto normal = face_normal(face, surface, u, v, tolerance);
    return normal && gp_Vec(*normal).Dot(gp_Vec(middle, surface.Value(u, v))) < 0.;
}

inline std::optional<BoreOpening> nearest_bore(const TopoDS_Shape& shape, const PickRay& ray,
                                               double visible_distance, double tolerance,
                                               const RepeatSources* sources = nullptr) {
    TopTools_IndexedDataMapOfShapeListOfShape adjacent;
    TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, adjacent);
    std::vector<BoreOpening> candidates;
    for (int i = 1; i <= adjacent.Extent(); ++i) {
        const auto edge = TopoDS::Edge(adjacent.FindKey(i));
        if (BRep_Tool::Degenerated(edge)) {
            continue;
        }
        const BRepAdaptor_Curve curve(edge);
        if (curve.GetType() != GeomAbs_Circle) {
            continue;
        }
        const auto rim = curve.Circle();
        const auto center = rim.Location();
        const auto axis = rim.Axis().Direction();
        for (const auto& entry : adjacent(i)) {
            const auto planar = TopoDS::Face(entry);
            const BRepAdaptor_Surface surface(planar);
            if (surface.GetType() != GeomAbs_Plane) {
                continue;
            }
            auto outward = surface.Plane().Axis().Direction();
            if (planar.Orientation() == TopAbs_REVERSED) {
                outward.Reverse();
            }
            const auto approach = ray.line.Direction().Dot(outward);
            if (approach >= -1e-10 || gp_Vec(axis).CrossMagnitude(gp_Vec(outward)) > 1e-8) {
                continue;
            }
            const auto distance = gp_Vec(ray.line.Location(), center).Dot(gp_Vec(outward)) / approach;
            if (distance < 0. || distance > visible_distance + tolerance || distance > ray.distance) {
                continue;
            }
            const auto witness = ray.line.Location().Translated(gp_Vec(ray.line.Direction()) * distance);
            const auto radial = witness.Distance(center);
            if (radial > rim.Radius() + ray.tolerance) {
                continue;
            }
            bool inward = false;
            int owner = 0;
            for (const auto& other : adjacent(i)) {
                if (is_bore_wall(TopoDS::Face(other), rim, outward, tolerance)) {
                    const int wall_owner = sources ? sources->owner(other) : 0;
                    owner = !inward || owner == wall_owner ? wall_owner : RepeatSources::ambiguous;
                    inward = true;
                }
            }
            if (!inward) {
                continue;
            }
            const double span = curve.LastParameter() - curve.FirstParameter();
            auto existing = std::find_if(candidates.begin(), candidates.end(), [&](const auto& candidate) {
                return candidate.center.Distance(center) <= tolerance &&
                       std::abs(candidate.radius - rim.Radius()) <= tolerance && candidate.outward.Dot(outward) > 1. - 1e-10;
            });
            if (existing == candidates.end()) {
                candidates.push_back({center, outward, rim.Radius(), span, distance, radial, owner});
            } else {
                existing->span += span;
                if (existing->owner != owner) {
                    existing->owner = RepeatSources::ambiguous;
                }
            }
            break;
        }
    }
    const BoreOpening* selected = nullptr;
    bool ambiguous = false;
    for (const auto& candidate : candidates) {
        if (std::abs(candidate.span - 2. * std::acos(-1.)) > 1e-6) {
            continue;
        }
        if (!selected || candidate.distance < selected->distance - tolerance ||
            (std::abs(candidate.distance - selected->distance) <= tolerance &&
             candidate.from_center < selected->from_center - tolerance)) {
            selected = &candidate;
            ambiguous = false;
        } else if (std::abs(candidate.distance - selected->distance) <= tolerance &&
                   std::abs(candidate.from_center - selected->from_center) <= tolerance) {
            ambiguous = true;
        }
    }
    return selected && !ambiguous ? std::optional<BoreOpening>(*selected) : std::nullopt;
}

inline void pick_bore(std::ostream& output, const TopoDS_Shape& shape, const PickRay& ray,
                       double visible_distance, double tolerance) {
    const auto selected = nearest_bore(shape, ray, visible_distance, tolerance);
    if (!selected) {
        output << "null";
        return;
    }
    output << "{\"kind\":\"bore\",\"radius_m\":" << selected->radius / 1000.
           << ",\"distance_m\":" << selected->distance / 1000. << ",\"center_m\":";
    pick_point(output, selected->center);
    output << ",\"normal\":";
    pick_direction(output, selected->outward);
    output << '}';
}

inline int first_visible_hit(IntCurvesFace_ShapeIntersector& hits, const TopoDS_Shape& shape,
                             const PickRay& ray, double tolerance) {
    hits.Load(shape, tolerance);
    hits.Perform(ray.line, 0., ray.distance);
    if (!hits.IsDone()) {
        throw std::runtime_error("Could not intersect the exact CAD shape");
    }
    int first = 0;
    double distance = ray.distance;
    for (int i = 1; i <= hits.NbPnt(); ++i) {
        const auto at = hits.WParameter(i);
        if (at >= 0. && at <= distance) {
            first = i;
            distance = at;
        }
    }
    return first;
}

inline int repeat_source(const TopoDS_Shape& shape, const RepeatSources& sources,
                         const PickRay& ray, double tolerance) {
    IntCurvesFace_ShapeIntersector hits;
    const int first = first_visible_hit(hits, shape, ray, tolerance);
    const double distance = first ? hits.WParameter(first) : ray.distance;
    if (const auto bore = nearest_bore(shape, ray, distance, tolerance, &sources)) {
        return bore->owner;
    }
    if (!first) {
        return 0;
    }
    if (const auto edge = nearest_edge(hits, first, ray, tolerance)) {
        TopTools_IndexedDataMapOfShapeListOfShape adjacent;
        TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, adjacent);
        const int index = adjacent.FindIndex(edge->edge);
        int owner = 0;
        if (index != 0) {
            for (const auto& face : adjacent(index)) {
                const int next = sources.owner(face);
                if (next == RepeatSources::ambiguous || (next > 0 && owner > 0 && next != owner)) {
                    return 0;
                }
                if (next > 0) {
                    owner = next;
                }
            }
        }
        if (owner > 0) {
            return owner;
        }
    }
    return unique_nearest_face(hits, first, tolerance) ? sources.owner(hits.Face(first)) : 0;
}

inline void pick(std::ostream& output, const TopoDS_Shape& shape, const PickRay& ray,
                 const std::string& mode, double tolerance) {
    IntCurvesFace_ShapeIntersector hits;
    const int first = first_visible_hit(hits, shape, ray, tolerance);
    output << "{\"version\":1,\"hit\":";
    if (mode == "bore") {
        const double distance = first == 0 ? ray.distance : hits.WParameter(first);
        pick_bore(output, shape, ray, distance, tolerance);
    } else if (first == 0 || (mode == "plane" && !unique_planar_interior(hits, first, tolerance)) ||
               (mode == "axis" && !unique_nearest_face(hits, first, tolerance))) {
        output << "null";
    } else if (mode == "edge") {
        pick_edge(output, hits, first, ray, tolerance);
    } else if (mode == "vertex") {
        pick_vertex(output, hits, first, ray, tolerance);
    } else {
        pick_face(output, hits, first, tolerance, mode == "plane");
    }
    output << "}\n";
}

inline void pick_stock_edge(std::ostream& output, const TopoDS_Shape& shape,
                            const StockReferences& references, const PickRay& ray, double tolerance) {
    IntCurvesFace_ShapeIntersector hits;
    const int first = first_visible_hit(hits, shape, ray, tolerance);
    const auto hit = first == 0 ? std::nullopt : nearest_edge(hits, first, ray, tolerance);
    // Classify the visible winner only. A generated edge can occlude a stock edge.
    const auto reference = hit ? references.identify(hit->edge, hit->witness) : std::nullopt;
    if (!reference) {
        output << "{\"version\":2,\"hit\":null}\n";
        return;
    }
    const BRepAdaptor_Curve curve(hit->edge);
    if (const auto* rim = std::get_if<StockRim>(&*reference)) {
        output << "{\"version\":2,\"hit\":{\"rim\":\"" << side_name(rim->side)
               << "\",\"point_m\":";
        pick_point(output, hit->witness);
        output << ",\"center_m\":";
        pick_point(output, curve.Circle().Location());
        output << ",\"rim_m\":[";
        const auto start = curve.FirstParameter();
        const auto interval = (curve.LastParameter() - start) / 24.;
        for (int i = 0; i <= 24; ++i) {
            if (i > 0) output << ',';
            pick_point(output, curve.Value(start + interval * i));
        }
        output << "],\"distance_m\":" << hit->distance / 1000. << "}}\n";
        return;
    }
    const auto& line = std::get<StockEdge>(*reference);
    const auto& [a, b] = line.planes;
    auto start = curve.Value(curve.FirstParameter());
    auto end = curve.Value(curve.LastParameter());
    const int coordinate = free_axis(line.planes) + 1;
    if (start.Coord(coordinate) > end.Coord(coordinate)) {
        std::swap(start, end);
    }
    output << "{\"version\":2,\"hit\":{\"planes\":[\"" << side_name(a) << "\",\"" << side_name(b)
           << "\"],\"at_m\":" << line.at_m << ",\"point_m\":";
    pick_point(output, hit->witness);
    output << ",\"endpoints_m\":[";
    pick_point(output, start);
    output << ',';
    pick_point(output, end);
    output << "],\"distance_m\":" << hit->distance / 1000. << "}}\n";
}

inline void pick_face_boundary(std::ostream& output, const TopoDS_Face& face) {
    TopTools_IndexedMapOfShape edges;
    TopExp::MapShapes(face, TopAbs_EDGE, edges);
    std::ostringstream boundary;
    boundary.imbue(std::locale::classic());
    boundary << std::setprecision(17);
    bool first_edge = true;
    if (edges.Extent() <= 64) {
        try {
            for (int i = 1; i <= edges.Extent(); ++i) {
                const auto edge = TopoDS::Edge(edges(i));
                if (BRep_Tool::Degenerated(edge)) {
                    continue;
                }
                const BRepAdaptor_Curve curve(edge);
                const double start = curve.FirstParameter();
                const double end = curve.LastParameter();
                if (!std::isfinite(start) || !std::isfinite(end) || end <= start) {
                    output << "[]";
                    return;
                }
                if (!first_edge) {
                    boundary << ',';
                }
                first_edge = false;
                boundary << '[';
                const int segments = curve.GetType() == GeomAbs_Line ? 1 : 24;
                for (int segment = 0; segment <= segments; ++segment) {
                    if (segment != 0) {
                        boundary << ',';
                    }
                    const double parameter = segment == segments ? end : start + (end - start) * segment / segments;
                    pick_point(boundary, curve.Value(parameter));
                }
                boundary << ']';
            }
        } catch (const Standard_Failure&) {
            output << "[]";
            return;
        }
    }
    output << '[' << boundary.str() << ']';
}

inline void pick_stock_face(std::ostream& output, const TopoDS_Shape& shape,
                            const StockReferences& references, const std::string& base,
                            const PickRay& ray, double tolerance) {
    IntCurvesFace_ShapeIntersector hits;
    const int first = first_visible_hit(hits, shape, ray, tolerance);
    const auto reject = [&](const char* reason) {
        output << "{\"version\":1,\"hit\":null,\"reason\":\"" << reason << "\"}\n";
    };
    if (first == 0) {
        return reject("no_hit");
    }
    if (!unique_nearest_face(hits, first, tolerance)) {
        return reject("ambiguous_nearest_face");
    }
    if (!planar_interior(hits, first)) {
        return reject("not_planar_interior");
    }
    // The visible winner must carry base-face history. Never search behind it.
    const auto reference = references.identify(hits.Face(first));
    if (reference.ambiguous) {
        return reject("ambiguous_stock_face");
    }
    if (!reference.side) {
        return reject("untracked_face");
    }
    output << "{\"version\":1,\"hit\":{\"base_feature\":\"" << base
           << "\",\"side\":\"" << side_name(*reference.side) << "\",\"point_m\":";
    pick_point(output, hits.Pnt(first));
    output << ",\"boundary_m\":";
    pick_face_boundary(output, hits.Face(first));
    output << ",\"distance_m\":" << hits.WParameter(first) / 1000. << "},\"reason\":null}\n";
}
} // namespace phoxal::cad
