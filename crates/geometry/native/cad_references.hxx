// Resolve authored stock faces and edges through the kernel's operation history.
#pragma once

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepBuilderAPI_MakeShape.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <BRep_Tool.hxx>
#include <TopExp.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopoDS.hxx>
#include <gp_Pnt.hxx>

#include <algorithm>
#include <array>
#include <cmath>
#include <iomanip>
#include <locale>
#include <map>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <variant>
#include <vector>

namespace phoxal::cad {
using Planes = std::array<int, 2>;
using Bounds = std::array<std::array<double, 3>, 2>;

// A plane is the signed one-based axis of the selected side of the base bounds.
inline int side(const std::string& token) {
    if (token.size() != 2 || (token[0] != '+' && token[0] != '-') ||
        token[1] < 'X' || token[1] > 'Z') {
        throw std::runtime_error("Use two signed local planes such as +Z -Y");
    }
    return (token[1] - 'X' + 1) * (token[0] == '+' ? 1 : -1);
}

inline int axis(int side) { return std::abs(side) - 1; }
inline int free_axis(const Planes& planes) { return 3 - axis(planes[0]) - axis(planes[1]); }

inline std::string side_name(int side) { return {side > 0 ? '+' : '-', "XYZ"[axis(side)]}; }

// Tangent coordinates follow ascending unselected axes: Y/Z, X/Z, or X/Y.
inline gp_Pnt point_on_side(int side, double normal, const std::array<double, 2>& tangent) {
    const int dim = axis(side);
    std::array<double, 3> point{};
    point[dim] = normal;
    point[dim == 0 ? 1 : 0] = tangent[0];
    point[dim == 2 ? 1 : 2] = tangent[1];
    return {point[0], point[1], point[2]};
}

struct StockEdge {
    Planes planes;
    double at_m;
};
struct StockRim {
    int side;
};
using EdgeReference = std::variant<StockEdge, StockRim>;

struct StockFace {
    std::optional<int> side;
    bool ambiguous;
};

enum class AnchorMiss { MissingFace, SplitFace, OutsideTrim, Boundary };

// Transient provenance for faces that survive an original repeatable operation.
class RepeatSources {
public:
    static constexpr int ambiguous = -1;

    explicit RepeatSources(const TopoDS_Shape& base) {
        TopExp::MapShapes(base, TopAbs_FACE, faces_);
        owners_.resize(faces_.Extent() + 1);
    }

    void advance(BRepBuilderAPI_MakeShape& operation, const TopoDS_Shape& result,
                 const TopoDS_Shape& tool, std::string_view feature) {
        TopTools_IndexedMapOfShape current;
        TopExp::MapShapes(result, TopAbs_FACE, current);
        constexpr int unseen = -2;
        std::vector<int> next(current.Extent() + 1, unseen);
        const auto carry = [&](const TopoDS_Shape& input, int owner) {
            const auto retain = [&](const TopoDS_Shape& face) {
                const int index = current.FindIndex(face);
                if (index != 0) {
                    int& candidate = next[index];
                    candidate = candidate == unseen || candidate == owner ? owner : ambiguous;
                }
            };
            retain(input);
            for (const auto& face : operation.Modified(input)) {
                retain(face);
            }
        };
        for (int i = 1; i <= faces_.Extent(); ++i) {
            carry(faces_(i), owners_[i]);
        }
        if (!tool.IsNull()) {
            int owner = 0;
            if (!feature.empty()) {
                owner = static_cast<int>(names_.size());
                names_.emplace_back(feature);
            }
            TopTools_IndexedMapOfShape tool_faces;
            TopExp::MapShapes(tool, TopAbs_FACE, tool_faces);
            for (int i = 1; i <= tool_faces.Extent(); ++i) {
                carry(tool_faces(i), owner);
            }
        }
        std::replace(next.begin(), next.end(), unseen, 0);
        faces_ = std::move(current);
        owners_ = std::move(next);
    }

    int owner(const TopoDS_Shape& face) const {
        return owners_[faces_.FindIndex(face)];
    }

    const std::string& name(int owner) const {
        return names_.at(owner);
    }

private:
    TopTools_IndexedMapOfShape faces_;
    std::vector<int> owners_;
    std::vector<std::string> names_{""};
};

class StockReferences {
public:
    StockReferences(const TopoDS_Shape& base, Bounds bounds, double tolerance,
                    const std::vector<Planes>& edges, const std::vector<int>& rims,
                    const std::vector<int>& faces)
        : bounds_(bounds), tolerance_(tolerance) {
        gather(base, TopAbs_EDGE, edges_, edges, [&](const auto& shape, const Planes& planes) {
            return span(TopoDS::Edge(shape), planes).has_value();
        });
        gather(base, TopAbs_FACE, faces_, faces, [&](const auto& shape, int side) {
            return on_face(TopoDS::Face(shape), side);
        });
        gather(base, TopAbs_EDGE, rims_, rims, [&](const auto& shape, int side) {
            return on_rim(TopoDS::Edge(shape), side);
        });
    }

    void track_repeat_sources(const TopoDS_Shape& base) {
        repeat_sources_.emplace(base);
    }

    const RepeatSources& repeat_sources() const { return repeat_sources_.value(); }

    void advance(BRepBuilderAPI_MakeShape& operation, const TopoDS_Shape& result,
                 const TopoDS_Shape& tool = {}, std::string_view feature = {}) {
        advance(operation, result, TopAbs_EDGE, edges_, [&](const auto& shape, const Planes& planes) {
            return span(TopoDS::Edge(shape), planes).has_value();
        });
        advance(operation, result, TopAbs_FACE, faces_, [&](const auto& shape, int side) {
            return on_face(TopoDS::Face(shape), side);
        });
        if (repeat_sources_) {
            repeat_sources_->advance(operation, result, tool, feature);
        }
    }

    TopoDS_Edge resolve(const Planes& planes, std::optional<double> at) const {
        TopoDS_Edge selected;
        std::vector<std::array<double, 2>> spans;
        const auto& candidates = edges_.at(planes);
        for (int i = 1; i <= candidates.Extent(); ++i) {
            const auto edge = TopoDS::Edge(candidates(i));
            const auto range = span(edge, planes);
            if (range && (!at || interior(*range, *at))) {
                selected = edge;
                spans.push_back(*range);
            }
        }
        if (spans.empty()) {
            throw std::runtime_error("edge reference is missing; review the base and selected planes");
        }
        if (spans.size() > 1) {
            std::sort(spans.begin(), spans.end());
            std::ostringstream message;
            message.imbue(std::locale::classic());
            message << "edge reference is ambiguous (" << spans.size()
                    << " matches); set at in metres inside the intended segment on local "
                    << "XYZ"[free_axis(planes)] << ". Candidate spans in millimetres:";
            for (std::size_t i = 0; i < std::min<std::size_t>(8, spans.size()); ++i) {
                message << std::setprecision(9) << " [" << spans[i][0] << ", " << spans[i][1] << "]";
            }
            if (spans.size() > 8) {
                message << " …";
            }
            throw std::runtime_error(message.str());
        }
        return selected;
    }

    TopoDS_Edge resolve_rim(int side) const {
        const auto& candidates = rims_.at(side);
        const auto name = side_name(side);
        if (candidates.IsEmpty()) {
            throw std::runtime_error("circular base rim " + name + " is missing");
        }
        if (candidates.Extent() != 1) {
            throw std::runtime_error("circular base rim " + name + " is ambiguous (" +
                                     std::to_string(candidates.Extent()) + " matches)");
        }
        return TopoDS::Edge(candidates(1));
    }

    std::optional<EdgeReference> identify(const TopoDS_Edge& edge, const gp_Pnt& witness) const {
        std::optional<EdgeReference> result;
        for (const auto& [side, candidates] : rims_) {
            if (candidates.Contains(edge)) {
                if (result || candidates.Extent() != 1) {
                    return std::nullopt;
                }
                result = StockRim{side};
            }
        }
        for (const auto& [planes, candidates] : edges_) {
            const int selected = candidates.FindIndex(edge);
            if (selected == 0) {
                continue;
            }
            const double at_m = witness.Coord(free_axis(planes) + 1) / 1000.;
            // Check the coordinate that will be replayed from authored metres.
            const double at = at_m * 1000.;
            const auto range = span(edge, planes);
            if (result || !range || !interior(*range, at)) {
                return std::nullopt;
            }
            for (int i = 1; i <= candidates.Extent(); ++i) {
                if (i == selected) {
                    continue;
                }
                const auto other = span(TopoDS::Edge(candidates(i)), planes);
                if (other && interior(*other, at)) {
                    return std::nullopt;
                }
            }
            result = StockEdge{planes, at_m};
        }
        return result;
    }

    TopoDS_Face resolve(int side) const {
        const auto& candidates = faces_.at(side);
        const auto name = side_name(side);
        if (candidates.IsEmpty()) {
            throw std::runtime_error("opening face " + name + " is missing from the base");
        }
        if (candidates.Extent() != 1) {
            throw std::runtime_error("opening face " + name + " is ambiguous (" +
                                     std::to_string(candidates.Extent()) + " matches)");
        }
        return TopoDS::Face(candidates(1));
    }

    std::variant<gp_Pnt, AnchorMiss> anchor(int side, const std::array<double, 2>& tangent) const {
        const auto& candidates = faces_.at(side);
        if (candidates.IsEmpty()) {
            return AnchorMiss::MissingFace;
        }
        if (candidates.Extent() != 1) {
            return AnchorMiss::SplitFace;
        }
        const auto face = TopoDS::Face(candidates(1));
        const double normal = BRepAdaptor_Surface(face).Plane().Location().Coord(axis(side) + 1);
        const auto point = point_on_side(side, normal, tangent);
        const BRepClass_FaceClassifier classifier(face, point, tolerance_);
        switch (classifier.State()) {
        case TopAbs_IN:
            return point;
        case TopAbs_ON:
            return AnchorMiss::Boundary;
        default:
            return AnchorMiss::OutsideTrim;
        }
    }

    StockFace identify(const TopoDS_Face& face) const {
        std::optional<int> result;
        for (const auto& [side, candidates] : faces_) {
            if (!candidates.Contains(face)) {
                continue;
            }
            if (result || candidates.Extent() != 1) {
                return {std::nullopt, true};
            }
            result = side;
        }
        return {result, false};
    }

    void clear_opening(int side) { faces_.at(side).Clear(); }

private:
    template<class Reference, class Matches>
    static void gather(const TopoDS_Shape& base, TopAbs_ShapeEnum type,
                       std::map<Reference, TopTools_IndexedMapOfShape>& candidates,
                       const std::vector<Reference>& references, Matches matches) {
        if (references.empty()) {
            return;
        }
        for (const auto& reference : references) {
            candidates.try_emplace(reference);
        }
        TopTools_IndexedMapOfShape shapes;
        TopExp::MapShapes(base, type, shapes);
        for (int i = 1; i <= shapes.Extent(); ++i) {
            for (auto& [reference, selected] : candidates) {
                if (matches(shapes(i), reference)) {
                    selected.Add(shapes(i));
                }
            }
        }
    }

    template<class Reference, class Matches>
    static void advance(BRepBuilderAPI_MakeShape& operation, const TopoDS_Shape& result,
                        TopAbs_ShapeEnum type,
                        std::map<Reference, TopTools_IndexedMapOfShape>& candidates, Matches matches) {
        if (candidates.empty()) {
            return;
        }
        TopTools_IndexedMapOfShape current;
        TopExp::MapShapes(result, type, current);
        for (auto& entry : candidates) {
            const auto& reference = entry.first;
            auto& previous = entry.second;
            TopTools_IndexedMapOfShape next;
            const auto retain = [&](const TopoDS_Shape& shape) {
                const int index = current.FindIndex(shape);
                if (index != 0 && matches(current(index), reference)) {
                    next.Add(current(index));
                }
            };
            for (int i = 1; i <= previous.Extent(); ++i) {
                retain(previous(i));
                for (const auto& modified : operation.Modified(previous(i))) {
                    retain(modified);
                }
            }
            previous = std::move(next);
        }
    }

    bool interior(const std::array<double, 2>& range, double at) const {
        return at > range[0] + tolerance_ && at < range[1] - tolerance_;
    }

    bool on_face(const TopoDS_Face& face, int side) const {
        const BRepAdaptor_Surface surface(face);
        if (surface.GetType() != GeomAbs_Plane) {
            return false;
        }
        const int dim = axis(side);
        const auto plane = surface.Plane();
        const double direction = face.Orientation() == TopAbs_REVERSED ? -1. : 1.;
        const double normal = direction * plane.Axis().Direction().Coord(dim + 1);
        return normal * (side > 0 ? 1. : -1.) >= 1. - 1e-10 &&
            std::abs(plane.Location().Coord(dim + 1) - bounds_[side > 0 ? 1 : 0][dim]) <= tolerance_;
    }

    bool on_rim(const TopoDS_Edge& edge, int side) const {
        if (BRep_Tool::Degenerated(edge)) {
            return false;
        }
        const BRepAdaptor_Curve curve(edge);
        if (curve.GetType() != GeomAbs_Circle ||
            std::abs((curve.LastParameter() - curve.FirstParameter()) - 2. * std::acos(-1.)) > 1e-8) {
            return false;
        }
        const int dim = axis(side);
        const auto circle = curve.Circle();
        return std::abs(circle.Axis().Direction().Coord(dim + 1)) >= 1. - 1e-10 &&
            std::abs(circle.Location().Coord(dim + 1) - bounds_[side > 0 ? 1 : 0][dim]) <= tolerance_;
    }

    std::optional<std::array<double, 2>> span(const TopoDS_Edge& edge, const Planes& planes) const {
        if (BRep_Tool::Degenerated(edge)) {
            return std::nullopt;
        }
        const BRepAdaptor_Curve curve(edge);
        if (curve.GetType() != GeomAbs_Line) {
            return std::nullopt;
        }
        const auto first = curve.Value(curve.FirstParameter());
        const auto last = curve.Value(curve.LastParameter());
        for (const int plane : planes) {
            const int dim = axis(plane);
            const double value = bounds_[plane > 0 ? 1 : 0][dim];
            if (std::abs(first.Coord(dim + 1) - value) > tolerance_ ||
                std::abs(last.Coord(dim + 1) - value) > tolerance_) {
                return std::nullopt;
            }
        }
        const int dim = free_axis(planes);
        const auto low = std::min(first.Coord(dim + 1), last.Coord(dim + 1));
        const auto high = std::max(first.Coord(dim + 1), last.Coord(dim + 1));
        if (!(high - low > tolerance_)) {
            return std::nullopt;
        }
        return std::array<double, 2>{low, high};
    }

    Bounds bounds_;
    double tolerance_;
    std::map<Planes, TopTools_IndexedMapOfShape> edges_;
    std::map<int, TopTools_IndexedMapOfShape> rims_;
    std::map<int, TopTools_IndexedMapOfShape> faces_;
    std::optional<RepeatSources> repeat_sources_;
};
} // namespace phoxal::cad
