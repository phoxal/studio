// Turn a resolved planar sketch into an exact extrusion or revolution.
#pragma once

#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakePolygon.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRepTools.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Wire.hxx>
#include <gp_Ax1.hxx>
#include <gp_Ax2.hxx>
#include <gp_Circ.hxx>
#include <gp_Pln.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>

#include <algorithm>
#include <array>
#include <cmath>
#include <istream>
#include <optional>
#include <stdexcept>
#include <string>
#include <variant>
#include <vector>

namespace phoxal::cad {
using ProfilePoint = std::array<double, 2>;

struct ContourSegment {
    ProfilePoint start;
    std::optional<ProfilePoint> through;
};

struct Profile {
    gp_Ax2 frame;
    double diameter = 0.;
    std::vector<ProfilePoint> points;
    std::vector<ContourSegment> contour;
};

struct Extrusion {
    double depth;
};

struct Revolution {
    std::array<double, 3> origin;
    std::array<double, 3> direction;
    double angle;
};

struct Sweep {
    Profile profile;
    std::vector<Profile> cutouts;
    std::variant<Extrusion, Revolution> operation;
};

inline void read_profile(std::istream& input, const std::string& kind, Profile& profile) {
    const auto point = [&]() {
        ProfilePoint p{};
        if (!(input >> p[0] >> p[1]) || !std::isfinite(p[0]) || !std::isfinite(p[1]) ||
            std::abs(p[0]) > 2e6 || std::abs(p[1]) > 2e6) {
            throw std::runtime_error("Invalid sketch coordinate");
        }
        return p;
    };
    if (kind == "circle") {
        profile.points.push_back(point());
        if (!(input >> profile.diameter) || !(profile.diameter >= 0.001 && profile.diameter <= 1e6)) {
            throw std::runtime_error("Invalid sketch circle diameter");
        }
    } else if (kind == "contour") {
        std::size_t count = 0;
        if (!(input >> count) || count < 2 || count > 64) {
            throw std::runtime_error("A sketch contour requires 2 to 64 segments");
        }
        bool has_arc = false;
        for (std::size_t i = 0; i < count; ++i) {
            std::string segment;
            if (!(input >> segment) || (segment != "line" && segment != "arc")) {
                throw std::runtime_error("Expected a line or arc sketch contour segment");
            }
            ContourSegment entry{point(), std::nullopt};
            if (segment == "arc") {
                entry.through = point();
                has_arc = true;
            }
            profile.contour.push_back(entry);
        }
        if (count == 2 && !has_arc) {
            throw std::runtime_error("A two-segment sketch contour requires an arc");
        }
    } else {
        std::size_t count = 0;
        if (kind != "polygon" || !(input >> count) || count < 3 || count > 64) {
            throw std::runtime_error("Expected one closed sketch profile");
        }
        for (std::size_t i = 0; i < count; ++i) {
            profile.points.push_back(point());
        }
    }
}

inline Sweep read_sweep(std::istream& input, const std::string& operation) {
    std::string plane;
    double offset = 0.;
    Sweep result;
    auto& profile = result.profile;
    if (!(input >> plane >> offset) || !std::isfinite(offset) || std::abs(offset) > 1e6) {
        throw std::runtime_error("Invalid sketch plane offset");
    }
    if (plane == "xy") {
        profile.frame = gp_Ax2(gp_Pnt(0., 0., offset), gp_Dir(0., 0., 1.), gp_Dir(1., 0., 0.));
    } else if (plane == "xz") {
        profile.frame = gp_Ax2(gp_Pnt(0., -offset, 0.), gp_Dir(0., -1., 0.), gp_Dir(1., 0., 0.));
    } else if (plane == "yz") {
        profile.frame = gp_Ax2(gp_Pnt(offset, 0., 0.), gp_Dir(1., 0., 0.), gp_Dir(0., 1., 0.));
    } else if (plane == "custom") {
        const auto read_vector = [&]() {
            std::array<double, 3> vector{};
            if (!(input >> vector[0] >> vector[1] >> vector[2]) ||
                !std::all_of(vector.begin(), vector.end(), [](double value) { return std::isfinite(value); })) {
                throw std::runtime_error("Custom sketch plane requires a finite origin, normal and X direction");
            }
            return vector;
        };
        const auto [ox, oy, oz] = read_vector();
        if (std::max({std::abs(ox), std::abs(oy), std::abs(oz)}) > 1e6) {
            throw std::runtime_error("Custom sketch plane origin is outside the supported range");
        }
        const auto [nx, ny, nz] = read_vector();
        const auto [ux, uy, uz] = read_vector();
        const gp_Vec normal(nx, ny, nz);
        const gp_Vec x_direction(ux, uy, uz);
        constexpr double frame_tolerance = 1e-9;
        if (std::abs(normal.SquareMagnitude() - 1.) > frame_tolerance ||
            std::abs(x_direction.SquareMagnitude() - 1.) > frame_tolerance ||
            std::abs(normal.Dot(x_direction)) > frame_tolerance) {
            throw std::runtime_error("Custom sketch plane requires perpendicular unit normal and X directions");
        }
        const gp_Dir direction(normal);
        const auto origin = gp_Pnt(ox, oy, oz).Translated(gp_Vec(direction) * offset);
        profile.frame = gp_Ax2(origin, direction, gp_Dir(x_direction));
    } else {
        throw std::runtime_error("Expected an XY, XZ, YZ or custom sketch plane");
    }
    const bool extrusion = operation == "extrude";
    if (extrusion) {
        double depth{};
        if (!(input >> depth) || !(std::abs(depth) >= 0.001 && std::abs(depth) <= 1e6)) {
            throw std::runtime_error("Invalid extrusion depth");
        }
        result.operation = Extrusion{depth};
    } else {
        Revolution revolve{};
        std::string axis;
        input >> axis;
        if (axis == "line" || axis == "line3d") {
            std::array<double, 3> end{};
            const auto dimensions = axis == "line3d" ? 3u : 2u;
            for (auto* point : {&revolve.origin, &end}) {
                for (std::size_t i = 0; i < dimensions; ++i) {
                    if (!(input >> (*point)[i]) || !(std::abs((*point)[i]) <= 1e6)) {
                        throw std::runtime_error("Invalid revolution axis line");
                    }
                }
            }
            for (std::size_t i = 0; i < dimensions; ++i) {
                revolve.direction[i] = end[i] - revolve.origin[i];
            }
            if (std::hypot(revolve.direction[0], revolve.direction[1]) < 0.001) {
                throw std::runtime_error("Revolution axis must span at least 1 µm along the sketch plane");
            }
        } else {
            double distance{};
            if ((axis != "0" && axis != "1") || !(input >> distance) || !(std::abs(distance) <= 1e6)) {
                throw std::runtime_error("Invalid revolution origin axis or offset");
            }
            const auto parallel = axis == "0" ? 0u : 1u;
            revolve.origin[1 - parallel] = distance;
            revolve.direction[parallel] = 1.;
        }
        if (!(input >> revolve.angle) || !(revolve.angle > 0. && revolve.angle <= 2. * std::acos(-1.))) {
            throw std::runtime_error("Invalid revolution axis, offset or angle");
        }
        result.operation = revolve;
    }
    std::string kind;
    input >> kind;
    if (kind != "region") {
        read_profile(input, kind, profile);
        return result;
    }
    std::size_t count = 0;
    if (!(input >> count) || count < 1 || count > 8) {
        throw std::runtime_error("A sketch region requires 1 to 8 cutouts");
    }
    input >> kind;
    read_profile(input, kind, profile);
    result.cutouts.resize(count);
    for (auto& cutout : result.cutouts) {
        cutout.frame = profile.frame;
        input >> kind;
        read_profile(input, kind, cutout);
    }
    return result;
}

inline BRepBuilderAPI_MakeEdge contour_arc(const gp_Pnt& start, const gp_Pnt& through,
                                           const gp_Pnt& end, double tolerance) {
    if (start.Distance(through) <= tolerance || end.Distance(through) <= tolerance) {
        throw std::runtime_error("A sketch arc requires three distinct points");
    }
    const gp_Vec chord(start, end);
    const double height = gp_Vec(start, through).Crossed(chord).Magnitude() / chord.Magnitude();
    if (height <= tolerance) {
        throw std::runtime_error("A sketch arc through point must be away from its chord line");
    }
    GC_MakeArcOfCircle arc(start, through, end);
    if (!arc.IsDone()) {
        throw std::runtime_error("Open Cascade could not construct the sketch arc");
    }
    return BRepBuilderAPI_MakeEdge(arc.Value());
}

inline TopoDS_Face profile_face(const Profile& profile, double tolerance, const gp_Pln* plane = nullptr) {
    const auto point = [&](const ProfilePoint& p) {
        return profile.frame.Location().Translated(gp_Vec(profile.frame.XDirection()) * p[0]
            + gp_Vec(profile.frame.YDirection()) * p[1]);
    };
    TopoDS_Wire wire;
    if (profile.diameter > 0.) {
        auto frame = profile.frame;
        frame.SetLocation(point(profile.points.front()));
        BRepBuilderAPI_MakeEdge edge(gp_Circ(frame, profile.diameter / 2.));
        wire = BRepBuilderAPI_MakeWire(edge.Edge()).Wire();
    } else if (!profile.contour.empty()) {
        BRepBuilderAPI_MakeWire contour;
        for (std::size_t i = 0; i < profile.contour.size(); ++i) {
            const auto& segment = profile.contour[i];
            const auto& next = profile.contour[(i + 1) % profile.contour.size()];
            const auto start = point(segment.start);
            const auto end = point(next.start);
            if (start.Distance(end) <= tolerance) {
                throw std::runtime_error("Adjacent contour starts must be distinct, including the closing segment");
            }
            auto edge = segment.through
                ? contour_arc(start, point(*segment.through), end, tolerance)
                : BRepBuilderAPI_MakeEdge(start, end);
            if (!edge.IsDone()) {
                throw std::runtime_error("Could not construct a sketch contour edge");
            }
            contour.Add(edge.Edge());
            if (!contour.IsDone()) {
                throw std::runtime_error("Could not connect the sketch contour edges");
            }
        }
        wire = contour.Wire();
        if (!BRep_Tool::IsClosed(wire)) {
            throw std::runtime_error("Could not close the sketch contour");
        }
    } else {
        BRepBuilderAPI_MakePolygon polygon;
        for (std::size_t i = 0; i < profile.points.size(); ++i) {
            const auto here = point(profile.points[i]);
            const auto next = point(profile.points[(i + 1) % profile.points.size()]);
            if (here.Distance(next) <= tolerance) {
                throw std::runtime_error("Adjacent sketch points must be distinct, including the closing segment");
            }
            polygon.Add(here);
        }
        polygon.Close();
        if (!polygon.IsDone()) {
            throw std::runtime_error("Could not close the sketch polygon");
        }
        wire = polygon.Wire();
    }
    auto face = plane ? BRepBuilderAPI_MakeFace(*plane, wire, true) : BRepBuilderAPI_MakeFace(wire, true);
    if (!face.IsDone() || !BRepCheck_Analyzer(face.Face()).IsValid()) {
        throw std::runtime_error("Sketch profile must enclose one valid planar region");
    }
    return face.Face();
}

inline TopoDS_Face region_face(const Sweep& sweep, double tolerance) {
    const gp_Pln plane(gp_Ax3(sweep.profile.frame));
    const auto outer = profile_face(sweep.profile, tolerance, &plane);
    const auto outline = BRepTools::OuterWire(outer);
    struct Boundary {
        TopoDS_Face face;
        TopoDS_Wire wire;
        gp_Pnt witness;
    };
    const auto separated = [&](const TopoDS_Wire& first, const TopoDS_Wire& second) {
        const BRepExtrema_DistShapeShape distance(first, second);
        return distance.IsDone() && distance.Value() > tolerance;
    };
    const auto classify = [&](const TopoDS_Face& face, const gp_Pnt& point) {
        return BRepClass_FaceClassifier(face, point, tolerance).State();
    };
    std::vector<Boundary> cutouts;
    for (const auto& cutout : sweep.cutouts) {
        const auto face = profile_face(cutout, tolerance, &plane);
        const auto wire = BRepTools::OuterWire(face);
        const TopExp_Explorer vertex(wire, TopAbs_VERTEX);
        if (!vertex.More()) {
            throw std::runtime_error("Could not locate a sketch cutout boundary point");
        }
        const auto witness = BRep_Tool::Pnt(TopoDS::Vertex(vertex.Current()));
        // Disjoint simple closed boundaries cannot leave or enter another region.
        if (!separated(outline, wire) || classify(outer, witness) != TopAbs_IN) {
            throw std::runtime_error("Sketch cutouts must lie strictly inside the outer boundary");
        }
        for (const auto& other : cutouts) {
            if (!separated(other.wire, wire) || classify(other.face, witness) != TopAbs_OUT ||
                classify(face, other.witness) != TopAbs_OUT) {
                throw std::runtime_error("Sketch cutouts must be disjoint and cannot be nested");
            }
        }
        cutouts.push_back({face, wire, witness});
    }
    // Each filled boundary was oriented by MakeFace on the same plane. A hole uses its reverse.
    BRepBuilderAPI_MakeFace region(outer);
    for (const auto& cutout : cutouts) {
        region.Add(TopoDS::Wire(cutout.wire.Reversed()));
    }
    if (!region.IsDone() || !BRepCheck_Analyzer(region.Face()).IsValid()) {
        throw std::runtime_error("Sketch cutouts must leave one valid planar material region");
    }
    return region.Face();
}

inline TopoDS_Shape sweep_shape(const Sweep& sweep, double tolerance) {
    const auto& profile = sweep.profile;
    const auto face = sweep.cutouts.empty() ? profile_face(profile, tolerance) : region_face(sweep, tolerance);
    if (const auto* extrusion = std::get_if<Extrusion>(&sweep.operation)) {
        BRepPrimAPI_MakePrism extrude(face, gp_Vec(profile.frame.Direction()) * extrusion->depth);
        if (!extrude.IsDone()) {
            throw std::runtime_error("Open Cascade could not extrude the sketch");
        }
        return extrude.Shape();
    }
    const auto& rotation = std::get<Revolution>(sweep.operation);
    const auto x = gp_Vec(profile.frame.XDirection());
    const auto y = gp_Vec(profile.frame.YDirection());
    const auto normal = gp_Vec(profile.frame.Direction());
    const auto projected_origin = profile.frame.Location().Translated(x * rotation.origin[0] + y * rotation.origin[1]);
    const auto projected_direction = x * rotation.direction[0] + y * rotation.direction[1];
    // Measure the exact boundary perpendicular to the axis projection. A trimmed arc can reach
    // farther across the axis than its endpoints and authored through point.
    gp_Trsf to_axis;
    to_axis.SetTransformation(gp_Ax3(projected_origin, profile.frame.Direction(), gp_Dir(projected_direction)));
    Bnd_Box bounds;
    BRepBndLib::AddOptimal(BRepTools::OuterWire(face).Moved(TopLoc_Location(to_axis)),
                           bounds, /*useTriangulation=*/false, /*useShapeTolerance=*/false);
    std::array<double, 3> low{}, high{};
    bounds.Get(low[0], low[1], low[2], high[0], high[1], high[2]);
    // A profile spanning the axis can sweep the same material twice.
    if (low[1] < -tolerance && high[1] > tolerance) {
        throw std::runtime_error(rotation.origin[2] == 0. && rotation.direction[2] == 0.
            ? "Sketch profile crosses the revolution axis"
            : "Sketch profile crosses the projection of the revolution axis");
    }
    const auto origin = projected_origin.Translated(normal * rotation.origin[2]);
    const auto direction = gp_Dir(projected_direction + normal * rotation.direction[2]);
    BRepPrimAPI_MakeRevol revolve(face, gp_Ax1(origin, direction), rotation.angle);
    if (!revolve.IsDone()) {
        throw std::runtime_error("Open Cascade could not revolve the sketch");
    }
    return revolve.Shape();
}
} // namespace phoxal::cad
