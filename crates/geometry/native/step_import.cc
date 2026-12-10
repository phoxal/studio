// Prepare display meshes and inspect exact geometry from the same STEP source.
#include "cad_pick.hxx"
#include "cad_profile.hxx"
#include "cad_references.hxx"

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepAlgoAPI_Section.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <BRepPrimAPI_MakeSphere.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <GProp_GProps.hxx>
#include <HeaderSection_FileName.hxx>
#include <Interface_EntityIterator.hxx>
#include <RWGltf_CafWriter.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <STEPCAFControl_Writer.hxx>
#include <Standard_Version.hxx>
#include <StepData_StepModel.hxx>
#include <TCollection_HAsciiString.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopoDS.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Ax2.hxx>
#include <gp_Pln.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>

#include <algorithm>
#include <array>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <locale>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <variant>
#include <vector>

namespace {
void require(bool ready, const char* message) {
    if (!ready) {
        throw std::runtime_error(message);
    }
}
namespace fs = std::filesystem;
constexpr double tolerance = 1e-5; // millimetres in the kernel
constexpr double seating_tolerance = 0.02;
constexpr std::size_t max_members = 32;
constexpr std::size_t max_export_parts = 128;

struct Member {
    std::size_t part;
    std::size_t solid;
    TopoDS_Shape shape;
    Bnd_Box bounds;
};

TopoDS_Shape read(const fs::path& path) {
    require(fs::is_regular_file(path) && fs::file_size(path) <= 64 * 1024 * 1024,
            "Expected a STEP file no larger than 64 MiB");
    STEPControl_Reader reader;
    require(reader.ReadFile(path.string().c_str()) == IFSelect_RetDone,
            "Open Cascade could not read the STEP file");
    // STEP unit conversion goes through the kernel, so the feed always uses millimetres.
    reader.SetSystemLengthUnit(1.0);
    require(reader.TransferRoots() > 0, "The STEP file did not produce any model roots");
    auto shape = reader.OneShape();
    require(!shape.IsNull(), "No STEP geometry was produced");
    std::size_t faces = 0;
    for (TopExp_Explorer explorer(shape, TopAbs_FACE); explorer.More(); explorer.Next()) {
        require(++faces <= 12000, "The STEP model exceeds 12,000 faces");
    }
    require(faces > 0 && BRepCheck_Analyzer(shape).IsValid(), "The STEP boundary representation is invalid");
    return shape;
}

void emit(std::ostream& output, const gp_Pnt& point) {
    output << ' ' << point.X() << ' ' << point.Y() << ' ' << point.Z();
}

void emit(std::ostream& output, const gp_Vec& vector) {
    output << ' ' << vector.X() << ' ' << vector.Y() << ' ' << vector.Z();
}

void cylinders(std::ostream& output, std::size_t part_id, const TopoDS_Shape& part,
               std::vector<Member>& members) {
    std::size_t solid_id = 0;
    std::size_t face_count = 0;
    std::size_t cylinder_count = 0;
    for (TopExp_Explorer solids(part, TopAbs_SOLID); solids.More(); solids.Next(), ++solid_id) {
        require(members.size() < max_members, "STEP solid inspection limit reached");
        Member member{part_id, solid_id, solids.Current(), Bnd_Box{}};
        BRepBndLib::Add(member.shape, member.bounds, false);
        require(!member.bounds.IsVoid(), "Could not bound an inspected STEP solid");
        members.push_back(member);
        for (TopExp_Explorer faces(member.shape, TopAbs_FACE); faces.More(); faces.Next()) {
            require(++face_count <= 12000, "STEP face inspection limit reached");
            const auto face = TopoDS::Face(faces.Current());
            const BRepAdaptor_Surface surface(face);
            if (surface.GetType() != GeomAbs_Cylinder) {
                continue;
            }
            const auto cylinder = surface.Cylinder();
            const double u0 = surface.FirstUParameter(), u1 = surface.LastUParameter();
            const double v0 = surface.FirstVParameter(), v1 = surface.LastVParameter();
            const double span = u1 - u0;
            const double radius = cylinder.Radius();
            const double expected = radius * span * (v1 - v0);
            if (!std::isfinite(expected) || expected <= tolerance) {
                continue;
            }
            GProp_GProps properties;
            BRepGProp::SurfaceProperties(face, properties);
            if (std::abs(properties.Mass() - expected) > std::max(tolerance, expected * 1e-5)) {
                continue; // Trimmed windows and other partial walls are not cylindrical evidence.
            }
            require(++cylinder_count <= 128, "STEP cylindrical face inspection limit reached");
            const auto axis = cylinder.Axis();
            const gp_Vec direction(axis.Direction());
            const auto start = axis.Location().Translated(direction * v0);
            const auto end = axis.Location().Translated(direction * v1);
            gp_Pnt p;
            gp_Vec du, dv;
            surface.D1(u0, v0, p, du, dv);
            auto radial = gp_Vec(start, p);
            radial -= direction * radial.Dot(direction);
            radial.Normalize();
            du.Normalize();
            auto normal = du.Crossed(dv);
            if (face.Orientation() == TopAbs_REVERSED) {
                normal.Reverse();
            }
            output << "cylinder " << part_id << ' ' << solid_id << ' '
                      << (normal.Dot(radial) < 0. ? "bore" : "outer") << ' ' << radius << ' ' << span;
            emit(output, start);
            emit(output, end);
            emit(output, radial);
            emit(output, du);
            output << '\n';
        }
    }
    require(solid_id > 0, "STEP model has no closed solid");
    output << "part " << part_id << ' ' << solid_id << ' ' << face_count << '\n';
}

struct Separation {
    double distance;
    double volume;
    gp_Pnt first;
    gp_Pnt second;
    gp_Pnt centre;
};

Separation separation(const TopoDS_Shape& a, const TopoDS_Shape& b) {
    const BRepExtrema_DistShapeShape distance(a, b);
    require(distance.IsDone() && distance.NbSolution() > 0, "STEP distance query did not finish");
    BRepAlgoAPI_Common common(a, b);
    require(common.IsDone() && !common.HasErrors(), "STEP interference query did not finish");
    GProp_GProps properties;
    BRepGProp::VolumeProperties(common.Shape(), properties);
    const auto volume = std::abs(properties.Mass());
    return {distance.Value(), volume, distance.PointOnShape1(1), distance.PointOnShape2(1),
            volume > 0. ? properties.CentreOfMass() : gp_Pnt{}};
}

void compare(std::ostream& output, const TopoDS_Shape& a, const TopoDS_Shape& b) {
    const auto fit = separation(a, b);
    output << fit.distance << ' ' << fit.volume << '\n';
}

constexpr int part_arguments = 13;

gp_Trsf placement(const std::array<double, 12>& m) {
    gp_Trsf transform;
    transform.SetValues(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7],
                        m[8], m[9], m[10], m[11]);
    require(!transform.IsNegative(), "STEP transforms must be proper rotations and positive scales");
    return transform;
}

TopoDS_Shape read_placed(char* const* fields) {
    std::array<double, 12> m{};
    for (std::size_t i = 0; i < m.size(); ++i) {
        std::istringstream value(fields[1 + i]);
        value.imbue(std::locale::classic());
        require((value >> m[i]) && value.eof() && std::isfinite(m[i]),
                "Expected a finite STEP transform coefficient");
    }
    BRepBuilderAPI_Transform moved(read(fields[0]), placement(m), false);
    require(moved.IsDone(), "Could not transform an inspected STEP part");
    return moved.Shape();
}

void inspect(int argc, char** argv) {
    const int count = (argc - 3) / part_arguments;
    require(count >= 1 && count <= 8 && (argc - 3) % part_arguments == 0,
            "Expected one to eight STEP files with a transform per file");
    std::ofstream output(argv[2]);
    output.imbue(std::locale::classic());
    require(output.is_open(), "Could not open the STEP inspection report");
    output << std::setprecision(17) << "step-fit-v2 " << OCC_VERSION_COMPLETE << '\n';
    std::vector<TopoDS_Shape> shapes;
    std::vector<Member> members;
    for (int part = 0; part < count; ++part) {
        const int first = 3 + part_arguments * part;
        shapes.push_back(read_placed(argv + first));
        cylinders(output, part, shapes.back(), members);
    }
    for (std::size_t a = 0; a < shapes.size(); ++a) {
        for (std::size_t b = a + 1; b < shapes.size(); ++b) {
            output << "pair " << a << ' ' << b << ' ';
            compare(output, shapes[a], shapes[b]);
        }
    }
    for (std::size_t a = 0; a < members.size(); ++a) {
        for (std::size_t b = a + 1; b < members.size(); ++b) {
            const auto& first = members[a];
            const auto& second = members[b];
            output << "member " << first.part << ' ' << first.solid << ' '
                   << second.part << ' ' << second.solid << ' ';
            const double minimum = first.bounds.Distance(second.bounds);
            if (minimum > seating_tolerance) {
                // The true separation is at least this large, with no common volume.
                output << minimum << " 0\n";
            } else {
                compare(output, first.shape, second.shape);
            }
        }
    }
    output.flush();
    require(output.good(), "Could not write the STEP inspection report");
}

bool has_closed_shells(const TopoDS_Shape& solid) {
    TopExp_Explorer shells(solid, TopAbs_SHELL);
    if (!shells.More()) {
        return false;
    }
    for (; shells.More(); shells.Next()) {
        if (!BRep_Tool::IsClosed(shells.Current())) {
            return false;
        }
    }
    return true;
}

TopoDS_Shape single_closed_solid(const TopoDS_Shape& shape) {
    TopExp_Explorer solids(shape, TopAbs_SOLID);
    if (!solids.More() || TopExp_Explorer(shape, TopAbs_FACE, TopAbs_SOLID).More()) {
        return {};
    }
    const auto solid = solids.Current();
    solids.Next();
    return !solids.More() && has_closed_shells(solid) ? solid : TopoDS_Shape{};
}

void write_mass(const TopoDS_Shape& shape, const char* path) {
    std::ofstream output(path);
    output.imbue(std::locale::classic());
    require(output.is_open(), "Could not open the STEP mass report");
    output << "step-mass-v1";
    const auto solid = single_closed_solid(shape);
    if (!solid.IsNull()) {
        GProp_GProps properties;
        // Adapt the integration for the centroid and inertia as well as volume.
        // Estimating only volume can break rotational symmetry on swept arcs.
        const auto error = BRepGProp::VolumePropertiesGK(
            solid, properties, 1e-8, /*OnlyClosed=*/true, /*IsUseSpan=*/true,
            /*CGFlag=*/true, /*IFlag=*/true);
        const auto volume = properties.Mass();
        if (std::isfinite(error) && error >= 0. && error <= 1e-7 &&
            std::isfinite(volume) && volume > 0.) {
            const auto inertia = properties.MatrixOfInertia();
            output << std::setprecision(17) << ' ' << volume;
            emit(output, properties.CentreOfMass());
            output << ' ' << inertia(1, 1) << ' ' << inertia(2, 2) << ' ' << inertia(3, 3)
                   << ' ' << inertia(1, 2) << ' ' << inertia(1, 3) << ' ' << inertia(2, 3)
                   << '\n';
            output.flush();
            require(output.good(), "Could not write the STEP mass report");
            return;
        }
    }
    output << " unavailable\n";
    output.flush();
    require(output.good(), "Could not write the STEP mass report");
}

void write_display_edges(const TopoDS_Shape& shape, const char* mesh_path) {
    constexpr std::size_t max_segments = 65536;
    TopTools_IndexedDataMapOfShapeListOfShape adjacency;
    TopExp::MapShapesAndUniqueAncestors(shape, TopAbs_EDGE, TopAbs_FACE, adjacency);
    std::ofstream output(std::string(mesh_path) + ".edges");
    output.imbue(std::locale::classic());
    output << "cad-edges-v1\n" << std::setprecision(17);
    std::size_t remaining = max_segments;
    for (int index = 1; index <= adjacency.Extent() && remaining > 0; ++index) {
        const auto edge = TopoDS::Edge(adjacency.FindKey(index));
        const auto& faces = adjacency.FindFromIndex(index);
        if (BRep_Tool::Degenerated(edge) || !BRep_Tool::IsGeometric(edge) ||
            (faces.Extent() == 1 && BRep_Tool::IsClosed(edge, TopoDS::Face(faces.First())))) {
            continue;
        }
        const BRepAdaptor_Curve curve(edge);
        const auto emit_segment = [&](const gp_Pnt& first, const gp_Pnt& last) {
            if (first.SquareDistance(last) <= 1e-20) {
                return;
            }
            output << first.X() * 0.001 << ' ' << first.Y() * 0.001 << ' ' << first.Z() * 0.001
                   << ' ' << last.X() * 0.001 << ' ' << last.Y() * 0.001 << ' ' << last.Z() * 0.001 << '\n';
            --remaining;
        };
        if (curve.GetType() == GeomAbs_Line) {
            emit_segment(curve.Value(curve.FirstParameter()), curve.Value(curve.LastParameter()));
        } else {
            const GCPnts_TangentialDeflection points(curve, /*angular*/ 0.25, /*linear*/ 0.025);
            // Keep each retained curve intact when the display budget is exhausted.
            if (points.NbPoints() < 2 || static_cast<std::size_t>(points.NbPoints() - 1) > remaining) {
                continue;
            }
            for (int i = 2; i <= points.NbPoints(); ++i) {
                emit_segment(points.Value(i - 1), points.Value(i));
            }
        }
    }
    output.flush();
    require(output.good(), "Could not write CAD display edges");
}

void tessellate(const TopoDS_Shape& shape, const char* output, bool display_edges = false) {
    const BRepMesh_IncrementalMesh mesh(shape, 0.025, false, 0.25, false);
    require(mesh.IsDone(), "Could not tessellate the STEP geometry");
    const Handle(TDocStd_Document) document = new TDocStd_Document("BinXCAF");
    XCAFDoc_DocumentTool::ShapeTool(document->Main())->AddShape(shape, true);
    RWGltf_CafWriter writer(output, true);
    writer.SetMergeFaces(true);
    // The private mesh preserves the STEP axes and converts millimetres to metres.
    auto& coordinates = writer.ChangeCoordinateSystemConverter();
    coordinates.SetInputCoordinateSystem(RWMesh_CoordinateSystem_Zup);
    coordinates.SetOutputCoordinateSystem(RWMesh_CoordinateSystem_Zup);
    coordinates.SetInputLengthUnit(0.001);
    coordinates.SetOutputLengthUnit(1.0);
    const TColStd_IndexedDataMapOfStringString info;
    require(writer.Perform(document, info, Message_ProgressRange()), "Could not write the derived STEP mesh");
    if (display_edges) {
        write_display_edges(shape, output);
    }
}

void prepare_import(const char* source, const char* mesh, const char* mass, const char* topology) {
    const auto shape = read(source);
    const bool single = !single_closed_solid(shape).IsNull();
    if (!single) {
        require(!TopExp_Explorer(shape, TopAbs_FACE, TopAbs_SOLID).More(),
                "STEP import requires closed solid bodies. Remove open surfaces before importing.");
        unsigned count = 0;
        for (TopExp_Explorer solids(shape, TopAbs_SOLID); solids.More(); solids.Next()) {
            require(has_closed_shells(solids.Current()),
                    "STEP import requires every body to be closed.");
            ++count;
        }
        require(count >= 2, "STEP import did not find any closed bodies.");
        write_mass(shape, mass);
        tessellate(shape, mesh, true);
    }
    std::ofstream output(topology);
    output << (single ? "single\n" : "assembly\n");
    output.flush();
    require(output.good(), "Could not write the STEP import type");
}

// A slightly wider test cutter must meet one uninterrupted cylindrical plug of
// material with two flat ends. This checks local clearance on nonrectangular stock.
bool crosses_stock(const TopoDS_Shape& shape, const TopoDS_Shape& cutter, double radius,
                   const gp_Dir& direction, std::optional<std::array<double, 2>> required_caps = {}) {
    BRepAlgoAPI_Common common(shape, cutter);
    if (!common.IsDone() || common.HasErrors()) {
        return false;
    }
    const auto plug = single_closed_solid(common.Shape());
    if (plug.IsNull()) {
        return false;
    }
    unsigned caps = 0;
    std::array<double, 2> cap_positions{};
    unsigned walls = 0;
    for (TopExp_Explorer faces(plug, TopAbs_FACE); faces.More(); faces.Next()) {
        const auto face = TopoDS::Face(faces.Current());
        const BRepAdaptor_Surface surface(face);
        if (surface.GetType() == GeomAbs_Plane) {
            const auto plane = surface.Plane();
            if (caps == cap_positions.size() ||
                std::abs(plane.Axis().Direction().Dot(direction)) < 1. - 1e-10) {
                return false;
            }
            cap_positions[caps++] = plane.Location().XYZ().Dot(direction.XYZ());
            continue;
        }
        if (surface.GetType() != GeomAbs_Cylinder) {
            return false;
        }
        const auto cylinder = surface.Cylinder();
        const double span = surface.LastUParameter() - surface.FirstUParameter();
        if (std::abs(cylinder.Radius() - radius) > tolerance * 0.1 ||
            std::abs(cylinder.Axis().Direction().Dot(direction)) < 1. - 1e-10 ||
            std::abs(span - 2. * std::acos(-1.)) > 1e-7) {
            return false;
        }
        const double expected = radius * span * (surface.LastVParameter() - surface.FirstVParameter());
        GProp_GProps properties;
        BRepGProp::SurfaceProperties(face, properties);
        if (expected <= 0. || std::abs(properties.Mass() - expected) > expected * 1e-6) {
            return false;
        }
        ++walls;
    }
    if (caps != 2 || walls != 1) {
        return false;
    }
    if (required_caps) {
        std::sort(cap_positions.begin(), cap_positions.end());
        return std::abs(cap_positions[0] - (*required_caps)[0]) <= tolerance &&
               std::abs(cap_positions[1] - (*required_caps)[1]) <= tolerance;
    }
    return true;
}

struct Hole {
    std::array<double, 2> center;
    double radius;
    int side;
    std::optional<double> depth;
};

struct ParallelBore {
    double x;
    double y;
    double radius;
};

enum class EdgeTreatmentKind { Chamfer, Fillet };

using EdgeSelection = std::variant<
    std::pair<phoxal::cad::Planes, std::optional<double>>, phoxal::cad::StockRim>;

struct EdgeTreatment {
    double size;
    EdgeTreatmentKind kind;
    std::vector<EdgeSelection> edges;
};

enum class BooleanMode { Add, Cut, Intersect };

struct BooleanSweep {
    phoxal::cad::Sweep sweep;
    BooleanMode mode;
};

struct Shell {
    double thickness;
    std::vector<int> openings;
};

struct Repeat {
    std::size_t source;
    std::vector<gp_Trsf> placements;
};

template <typename Apply>
void place_copies(const Repeat& repeat, const Apply& apply) {
    std::size_t occurrence = 2;
    for (const auto& transform : repeat.placements) {
        try {
            apply(transform);
        } catch (const Standard_Failure& error) {
            throw std::runtime_error("Position " + std::to_string(occurrence) + ": " + error.GetMessageString());
        } catch (const std::runtime_error& error) {
            throw std::runtime_error("Position " + std::to_string(occurrence) + ": " + error.what());
        }
        ++occurrence;
    }
}

struct CadFeature {
    std::string id;
    std::variant<Hole, EdgeTreatment, BooleanSweep, Shell, Repeat> operation;
};

bool cad_length(double value) { return value >= 0.001 && value <= 1e6; }

gp_Dir cad_direction(const std::string& axis) {
    require(axis == "x" || axis == "y" || axis == "z", "Use an X, Y or Z axis");
    return gp_Dir(axis == "x", axis == "y", axis == "z");
}

gp_Dir repetition_direction(const std::string& axis) {
    if (axis == "x" || axis == "y" || axis == "z") {
        return cad_direction(axis);
    }
    double x{}, y{}, z{};
    char first{}, second{};
    std::istringstream vector(axis);
    require(bool(vector >> x >> first >> y >> second >> z) && first == ',' && second == ',' &&
            vector.eof() && std::abs(std::hypot(x, y, z) - 1.) <= 1e-8,
            "Expected a principal axis or a unit direction");
    return gp_Dir(x, y, z);
}

std::vector<gp_Trsf> read_placements(std::istream& input, const std::string& operation) {
    gp_Trsf transform;
    if (operation == "mirror") {
        std::string plane;
        double offset{};
        require(bool(input >> plane >> offset) && std::abs(offset) <= 1e6,
                "Expected a mirror plane and bounded offset");
        const auto normal = plane == "xy" || plane == "xz" || plane == "yz"
            ? gp_Dir(plane == "yz", plane == "xz", plane == "xy")
            : repetition_direction(plane);
        transform.SetMirror(gp_Ax2(gp_Pnt(normal.XYZ() * offset), normal));
        return {transform};
    }
    std::string axis;
    unsigned count{};
    require(bool(input >> axis >> count) && count >= 2 && count <= 64,
            "Expected a pattern axis and 2 to 64 occurrences");
    const auto direction = repetition_direction(axis);
    std::vector<gp_Trsf> copies;
    copies.reserve(count - 1);
    if (operation == "linear_pattern" || operation == "grid_pattern") {
        double spacing{};
        require(bool(input >> spacing) && cad_length(std::abs(spacing)),
                "Expected a nonzero pattern spacing");
        unsigned rows = 1;
        gp_Vec row_step(0., 0., 0.);
        if (operation == "grid_pattern") {
            std::string row_axis;
            double row_spacing{};
            require(bool(input >> row_axis >> rows >> row_spacing) &&
                    rows >= 2 && rows <= 64 && count * rows <= 64 &&
                    cad_length(std::abs(row_spacing)), "Invalid second pattern direction");
            const auto row_direction = repetition_direction(row_axis);
            require(std::abs(direction.Dot(row_direction)) < 1. - 1e-8,
                    "The second pattern direction must not be parallel to the first");
            row_step = gp_Vec(row_direction) * row_spacing;
        }
        const auto column_step = gp_Vec(direction) * spacing;
        copies.reserve(count * rows - 1);
        for (unsigned row = 0; row < rows; ++row) {
            for (unsigned column = row == 0 ? 1 : 0; column < count; ++column) {
                transform.SetTranslation(column_step * column + row_step * row);
                copies.push_back(transform);
            }
        }
    } else {
        double x{}, y{}, z{}, angle{};
        const double turn = 2. * std::acos(-1.);
        require(bool(input >> x >> y >> z >> angle) && std::abs(x) <= 1e6 &&
                std::abs(y) <= 1e6 && std::abs(z) <= 1e6 &&
                std::abs(angle) > 0. && std::abs(angle) <= turn,
                "Expected a bounded pattern center and nonzero angle up to one turn");
        const gp_Ax1 rotation(gp_Pnt(x, y, z), direction);
        const double step = angle / (std::abs(angle) == turn ? count : count - 1);
        for (unsigned i = 1; i < count; ++i) {
            transform.SetRotation(rotation, step * i);
            copies.push_back(transform);
        }
    }
    return copies;
}

struct CadFeatureFailure : std::runtime_error {
    std::string id;

    CadFeatureFailure(const char* kind, const std::string& feature, const char* cause)
        : std::runtime_error(std::string(kind) + " '" + feature + "': " +
                             (cause ? cause : "Open Cascade rejected the geometry")),
          id(feature) {}
};

std::vector<CadFeature> read_features(std::istream& input, const std::string& base) {
    std::vector<CadFeature> features;
    std::string operation, id;
    while (input >> operation) {
        require(features.size() < 64 && bool(input >> id), "Invalid CAD feature");
        try {
            if (operation == "hole") {
                double x{}, y{}, diameter{};
                std::string side, depth;
                require(bool(input >> side >> x >> y >> diameter >> depth) && cad_length(diameter) &&
                        std::isfinite(x) && std::isfinite(y), "Invalid CAD hole operation");
                Hole hole{{x, y}, diameter / 2., phoxal::cad::side(side), {}};
                if (depth != "through") {
                    std::istringstream length(depth);
                    length.imbue(std::locale::classic());
                    double value{};
                    require(bool(length >> value) && length.eof() && cad_length(value),
                            "Expected through or a positive blind hole depth");
                    hole.depth = value;
                }
                features.push_back({id, hole});
                continue;
            }
            if (operation == "extrude" || operation == "revolve") {
                std::string mode;
                require(bool(input >> mode) && (mode == "add" || mode == "cut" || mode == "intersect"),
                        "Expected add, cut or intersect for a sketch operation");
                const auto boolean_mode = mode == "add" ? BooleanMode::Add :
                    mode == "cut" ? BooleanMode::Cut : BooleanMode::Intersect;
                features.push_back({id, BooleanSweep{phoxal::cad::read_sweep(input, operation), boolean_mode}});
                continue;
            }
            if (operation == "shell") {
                Shell shell{};
                std::string owner, side;
                unsigned count{};
                require(bool(input >> owner >> shell.thickness >> count) && owner == base &&
                        cad_length(shell.thickness) && count >= 1 && count <= 6,
                        "Expected positive shell thickness and openings on the CAD base");
                for (unsigned i = 0; i < count; ++i) {
                    require(bool(input >> side), "Expected a signed opening side");
                    const int opening = phoxal::cad::side(side);
                    require(std::find(shell.openings.begin(), shell.openings.end(), opening) ==
                            shell.openings.end(), "Shell opening sides must be distinct");
                    shell.openings.push_back(opening);
                }
                features.push_back({id, std::move(shell)});
                continue;
            }
            if (operation == "mirror" || operation == "linear_pattern" ||
                    operation == "grid_pattern" || operation == "circular_pattern") {
                std::string source;
                require(bool(input >> source), "Expected the source feature to repeat");
                const auto prior = std::find_if(features.begin(), features.end(),
                    [&](const CadFeature& feature) { return feature.id == source; });
                require(prior != features.end() && (std::holds_alternative<Hole>(prior->operation) ||
                        std::holds_alternative<BooleanSweep>(prior->operation)),
                        "Select an earlier hole or Boolean sketch feature");
                const auto index = static_cast<std::size_t>(prior - features.begin());
                features.push_back({id, Repeat{index, read_placements(input, operation)}});
                continue;
            }
            std::string owner;
            double size{};
            unsigned count{};
            require((operation == "chamfer" || operation == "fillet") &&
                    bool(input >> owner >> size >> count) && cad_length(size) &&
                    owner == base && count >= 1 && count <= 64,
                    "Expected a chamfer or fillet with 1 to 64 edge references to the CAD base");
            const auto kind = operation == "chamfer" ? EdgeTreatmentKind::Chamfer : EdgeTreatmentKind::Fillet;
            EdgeTreatment treatment{size, kind, {}};
            treatment.edges.reserve(count);
            for (unsigned i = 0; i < count; ++i) {
                std::string first, second, witness;
                require(bool(input >> first >> second), "Expected an edge reference");
                if (first == "rim") {
                    treatment.edges.push_back(phoxal::cad::StockRim{phoxal::cad::side(second)});
                    continue;
                }
                require(bool(input >> witness), "Expected an edge reference position");
                phoxal::cad::Planes planes{phoxal::cad::side(first), phoxal::cad::side(second)};
                require(phoxal::cad::axis(planes[0]) != phoxal::cad::axis(planes[1]),
                        "The two signed planes must use different local axes");
                if (phoxal::cad::axis(planes[0]) > phoxal::cad::axis(planes[1])) {
                    std::swap(planes[0], planes[1]);
                }
                std::optional<double> at;
                if (witness != "any") {
                    std::istringstream position(witness);
                    position.imbue(std::locale::classic());
                    double coordinate{};
                    require(bool(position >> coordinate) && position.eof() && std::isfinite(coordinate),
                            "Expected a finite position on the selected edge");
                    at = coordinate;
                }
                treatment.edges.emplace_back(std::make_pair(planes, at));
            }
            features.push_back({id, std::move(treatment)});
        } catch (const std::runtime_error& error) {
            throw CadFeatureFailure("CAD feature", id, error.what());
        }
    }
    require(input.eof() && !input.bad(), "Could not read the CAD model");
    return features;
}

void cut_cylinder(TopoDS_Shape& shape, const gp_Ax2& axis, double height, double radius,
                  phoxal::cad::StockReferences& references, std::string_view feature) {
    const auto cutter = BRepPrimAPI_MakeCylinder(axis, radius, height).Shape();
    BRepAlgoAPI_Cut cut(shape, cutter);
    require(cut.IsDone() && !cut.HasErrors() && !single_closed_solid(cut.Shape()).IsNull() &&
            BRepCheck_Analyzer(cut.Shape()).IsValid(), "Open Cascade could not rebuild a valid hole");
    references.advance(cut, cut.Shape(), cutter, feature);
    shape = cut.Shape();
}

gp_Ax1 hole_axis(const Hole& hole, const phoxal::cad::Bounds& base_bounds) {
    const int axis = phoxal::cad::axis(hole.side);
    std::array<double, 3> direction{};
    const auto point = phoxal::cad::point_on_side(
        hole.side, base_bounds[hole.side > 0 ? 1 : 0][axis], hole.center);
    direction[axis] = hole.side > 0 ? -1. : 1.;
    return gp_Ax1(point, gp_Dir(direction[0], direction[1], direction[2]));
}

void build_hole(TopoDS_Shape& shape, const Hole& hole, const gp_Ax1& drilling,
                const phoxal::cad::Bounds& bounds, std::vector<ParallelBore>& holes,
                bool& check_stock, bool imported, phoxal::cad::StockReferences& references,
                std::string_view feature = {}) {
    const auto center = drilling.Location();
    const auto direction = drilling.Direction();
    const auto clearance = hole.radius + tolerance;
    if (hole.depth) {
        const double depth = *hole.depth;
        const double margin = std::max(1., depth * 1e-6);
        const gp_Ax2 cutter(center.Translated(gp_Vec(direction) * -margin), direction);
        // Check slightly beyond the tool tip to prove the hole leaves material for a floor.
        const double proof_depth = depth + 4. * tolerance;
        const double entry = center.XYZ().Dot(direction.XYZ());
        require(crosses_stock(shape, BRepPrimAPI_MakeCylinder(cutter, clearance, margin + proof_depth).Shape(),
                             clearance, direction, std::array<double, 2>{entry, entry + proof_depth}),
                "Blind hole needs a flat entry and uninterrupted stock beyond its floor");
        cut_cylinder(shape, cutter, margin + depth, hole.radius, references, feature);
        check_stock = true;
        return;
    }

    const auto& [low, high] = bounds;
    const bool along_z = std::hypot(direction.X(), direction.Y()) < 1e-12;
    if (along_z) {
        require(center.X() - clearance > low[0] && center.X() + clearance < high[0] &&
                center.Y() - clearance > low[1] && center.Y() + clearance < high[1],
                "keep the bore inside the solid");
        for (const auto& prior : holes) {
            require(std::hypot(center.X() - prior.x, center.Y() - prior.y) > hole.radius + prior.radius + tolerance,
                    "the bore touches or intersects an earlier bore");
        }
    }

    // Project the stock bounds onto the bore so the cutter reaches both ends even
    // when a pattern rotates the bore out of its original plane.
    double start{}, end{};
    for (int axis = 0; axis < 3; ++axis) {
        const auto a = (low[axis] - center.Coord(axis + 1)) * direction.Coord(axis + 1);
        const auto b = (high[axis] - center.Coord(axis + 1)) * direction.Coord(axis + 1);
        start += std::min(a, b);
        end += std::max(a, b);
    }
    const auto depth = end - start;
    const auto margin = std::max(1., depth * 1e-6);
    const gp_Ax2 cutter(center.Translated(gp_Vec(direction) * (start - margin)), direction);
    const auto height = depth + 2. * margin;
    if (check_stock || !along_z) {
        require(crosses_stock(shape, BRepPrimAPI_MakeCylinder(cutter, clearance, height).Shape(),
                             clearance, direction),
                imported ? "the bore must cross one uninterrupted thickness of the STEP base with flat entry and exit"
                         : "the bore must cross one uninterrupted thickness with flat entry and exit");
    }
    cut_cylinder(shape, cutter, height, hole.radius, references, feature);
    if (along_z) {
        holes.push_back({center.X(), center.Y(), hole.radius});
    } else {
        check_stock = true;
    }
}

void build_edge_treatment(TopoDS_Shape& shape, const EdgeTreatment& feature,
                          phoxal::cad::StockReferences& references, const char* preview) {
    TopTools_IndexedMapOfShape selected;
    for (std::size_t i = 0; i < feature.edges.size(); ++i) {
        const auto& reference = feature.edges[i];
        try {
            TopoDS_Edge edge;
            if (const auto* rim = std::get_if<phoxal::cad::StockRim>(&reference)) {
                edge = references.resolve_rim(rim->side);
            } else {
                const auto& [planes, at] = std::get<0>(reference);
                edge = references.resolve(planes, at);
            }
            require(!selected.Contains(edge), "multiple references select the same edge");
            selected.Add(edge);
        } catch (const std::runtime_error& error) {
            throw std::runtime_error(std::string(error.what()) +
                                     " (edge selection " + std::to_string(i + 1) + ")");
        }
    }
    if (preview) {
        std::ofstream output(preview);
        output.imbue(std::locale::classic());
        output << std::setprecision(17) << '[';
        bool first = true;
        for (int i = 1; i <= selected.Extent(); ++i) {
            const BRepAdaptor_Curve curve(TopoDS::Edge(selected(i)));
            const auto segments = curve.GetType() == GeomAbs_Circle ? 24 : 1;
            const auto start = curve.FirstParameter();
            const auto interval = (curve.LastParameter() - start) / segments;
            for (int segment = 0; segment < segments; ++segment) {
                if (!first) output << ',';
                first = false;
                output << '[';
                phoxal::cad::pick_point(output, curve.Value(start + interval * segment));
                output << ',';
                phoxal::cad::pick_point(output, curve.Value(start + interval * (segment + 1)));
                output << ']';
            }
        }
        output << "]\n";
        output.flush();
        require(output.good(), "Could not write the affected CAD edges");
    }
    const auto finish = [&](BRepFilletAPI_LocalOperation& builder, const char* name) {
        // OCCT can extend a contour along tangent edges. Require exactly the authored selection.
        TopTools_IndexedMapOfShape contours;
        for (int i = 1; i <= builder.NbContours(); ++i) {
            for (int j = 1; j <= builder.NbEdges(i); ++j) {
                const auto& edge = builder.Edge(i, j);
                require(selected.Contains(edge), "the treatment would extend onto an unselected tangent edge");
                contours.Add(edge);
            }
        }
        require(contours.Extent() == selected.Extent(), "Open Cascade could not include every selected edge");
        builder.Build();
        if (!builder.IsDone() || single_closed_solid(builder.Shape()).IsNull() ||
            !BRepCheck_Analyzer(builder.Shape()).IsValid()) {
            throw std::runtime_error(std::string("Open Cascade could not rebuild a valid ") + name);
        }
        references.advance(builder, builder.Shape());
        shape = builder.Shape();
    };
    if (feature.kind == EdgeTreatmentKind::Chamfer) {
        BRepFilletAPI_MakeChamfer chamfer(shape);
        for (int i = 1; i <= selected.Extent(); ++i) {
            chamfer.Add(feature.size, TopoDS::Edge(selected(i)));
        }
        finish(chamfer, "chamfer");
    } else {
        BRepFilletAPI_MakeFillet fillet(shape);
        for (int i = 1; i <= selected.Extent(); ++i) {
            fillet.Add(feature.size, TopoDS::Edge(selected(i)));
        }
        finish(fillet, "fillet");
    }
}

phoxal::cad::Bounds cad_bounds(const TopoDS_Shape& shape) {
    Bnd_Box bounds;
    BRepBndLib::AddOptimal(shape, bounds, false, false);
    require(!bounds.IsVoid() && !bounds.IsOpen(), "Could not bound the CAD shape");
    phoxal::cad::Bounds result{};
    auto& [low, high] = result;
    bounds.Get(low[0], low[1], low[2], high[0], high[1], high[2]);
    return result;
}

void apply_boolean_tool(TopoDS_Shape& shape, const TopoDS_Shape& tool, BooleanMode mode,
                        phoxal::cad::StockReferences& references, std::string_view feature = {}) {
    require(!single_closed_solid(tool).IsNull() && BRepCheck_Analyzer(tool).IsValid(),
            "Sketch operation must create one valid closed solid");
    const auto finish = [&](BRepAlgoAPI_BooleanOperation& operation) {
        require(operation.IsDone() && !operation.HasErrors() &&
                !single_closed_solid(operation.Shape()).IsNull() &&
                BRepCheck_Analyzer(operation.Shape()).IsValid(),
                "Sketch operation must leave one closed solid");
        GProp_GProps before, after;
        BRepGProp::VolumeProperties(shape, before);
        BRepGProp::VolumeProperties(operation.Shape(), after);
        const double change = (after.Mass() - before.Mass()) * (mode == BooleanMode::Add ? 1. : -1.);
        require(after.Mass() > 0. &&
                change > std::max(tolerance * tolerance * tolerance, before.Mass() * 1e-11),
                mode == BooleanMode::Add ? "The added shape must contribute material" :
                mode == BooleanMode::Cut ? "The cut must remove material" : "The intersection must trim material");
        references.advance(operation, operation.Shape(), tool, feature);
        shape = operation.Shape();
    };
    switch (mode) {
    case BooleanMode::Cut: {
        BRepAlgoAPI_Cut operation(shape, tool);
        finish(operation);
        break;
    }
    case BooleanMode::Add: {
        BRepAlgoAPI_Fuse operation(shape, tool);
        finish(operation);
        break;
    }
    case BooleanMode::Intersect: {
        BRepAlgoAPI_Common operation(shape, tool);
        finish(operation);
        break;
    }
    }
}

void build_shell(TopoDS_Shape& shape, const Shell& feature, phoxal::cad::StockReferences& references) {
    TopTools_ListOfShape openings;
    for (const int side : feature.openings) {
        openings.Append(references.resolve(side));
    }
    BRepOffsetAPI_MakeThickSolid shell;
    shell.MakeThickSolidByJoin(single_closed_solid(shape), openings, -feature.thickness,
                               tolerance, BRepOffset_Skin, false, false, GeomAbs_Intersection);
    require(shell.IsDone() && !single_closed_solid(shell.Shape()).IsNull() &&
            BRepCheck_Analyzer(shell.Shape()).IsValid(),
            "Could not build a closed shell at this thickness and opening");
    GProp_GProps before, after;
    BRepGProp::VolumeProperties(shape, before);
    BRepGProp::VolumeProperties(shell.Shape(), after);
    require(after.Mass() > 0. && before.Mass() - after.Mass() >
            std::max(tolerance * tolerance * tolerance, before.Mass() * 1e-11),
            "Shell thickness must leave walls and remove interior material");
    references.advance(shell, shell.Shape());
    // A rim made from the opening face cannot stand in for that face later.
    for (const int side : feature.openings) {
        references.clear_opening(side);
    }
    shape = shell.Shape();
}

struct EvaluatedCad {
    TopoDS_Shape shape;
    phoxal::cad::StockReferences references;
    std::string base_feature;
};

enum class StockTracking { Features, AllEdges, AllFaces, BoxFaces, RepeatSources };

bool stock_feature_id(const std::string& id) {
    return !id.empty() && id.size() <= 128 && std::all_of(id.begin(), id.end(), [](char c) {
        return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
            (c >= '0' && c <= '9') || c == '-' || c == '_';
    });
}

TopoDS_Shape centered_cylinder(double radius, double height) {
    const gp_Ax2 axis(gp_Pnt(0., 0., -height / 2.), gp_Dir(0., 0., 1.));
    return BRepPrimAPI_MakeCylinder(axis, radius, height).Shape();
}

EvaluatedCad build_cad(const char* path, const char* base_path,
                       StockTracking tracking = StockTracking::Features,
                       const char* preview = nullptr) {
    require(fs::is_regular_file(path) && fs::file_size(path) <= 256 * 1024,
            "Expected a bounded CAD model");
    std::ifstream input(path);
    input.imbue(std::locale::classic());
    std::string version, operation, id;
    double x{}, y{}, z{};
    require(bool(input >> version >> operation >> id) && version == "cad-v9",
            "Expected a CAD base feature");
    TopoDS_Shape shape;
    phoxal::cad::Bounds bounds{};
    const bool analytic_box = operation == "box" && !base_path;
    if (tracking == StockTracking::BoxFaces) {
        require(analytic_box, "Stock face picking requires an authored CAD Box base");
    }
    if (tracking == StockTracking::AllFaces || tracking == StockTracking::BoxFaces) {
        require(stock_feature_id(id), "Invalid CAD base feature ID");
    }
    try {
        if (operation == "step" && base_path) {
            shape = single_closed_solid(read(base_path));
            require(!shape.IsNull(), "the STEP base must contain one closed solid");
        } else if ((operation == "extrude" || operation == "revolve") && !base_path) {
            shape = phoxal::cad::sweep_shape(phoxal::cad::read_sweep(input, operation), tolerance);
            require(!single_closed_solid(shape).IsNull() && BRepCheck_Analyzer(shape).IsValid(),
                    "the sketch base must contain one valid closed solid");
        } else if (operation == "cylinder" && !base_path) {
            require(bool(input >> x >> z) && cad_length(x) && cad_length(z) && cad_length(2. * x),
                    "Expected CAD cylinder radius and length in millimetres");
            shape = centered_cylinder(x, z);
        } else {
            require(analytic_box && bool(input >> x >> y >> z) &&
                    cad_length(x) && cad_length(y) && cad_length(z), "Expected a CAD base in millimetres");
            shape = BRepPrimAPI_MakeBox(gp_Pnt(-x / 2., -y / 2., -z / 2.), x, y, z).Shape();
        }
        bounds = cad_bounds(shape);
        const auto& [low, high] = bounds;
        require(cad_length(high[0] - low[0]) && cad_length(high[1] - low[1]) &&
                cad_length(high[2] - low[2]), "CAD base dimensions are outside the supported range");
    } catch (const Standard_Failure& error) {
        throw CadFeatureFailure("CAD base", id, error.GetMessageString());
    } catch (const std::runtime_error& error) {
        throw CadFeatureFailure("CAD base", id, error.what());
    }
    const auto features = read_features(input, id);
    require(!preview || (!features.empty() &&
            (std::holds_alternative<BooleanSweep>(features.back().operation) ||
             std::holds_alternative<EdgeTreatment>(features.back().operation))),
            "Expected a final Boolean or edge treatment for the feature preview");
    std::vector<phoxal::cad::Planes> edge_references;
    std::vector<int> rim_references;
    std::vector<int> face_references;
    if (tracking == StockTracking::AllEdges) {
        rim_references = {-3, -2, -1, 1, 2, 3};
        for (int first = 1; first <= 3; ++first) {
            for (int second = first + 1; second <= 3; ++second) {
                for (const int a : {-first, first}) {
                    for (const int b : {-second, second}) {
                        edge_references.push_back({a, b});
                    }
                }
            }
        }
    }
    if (tracking == StockTracking::AllFaces || tracking == StockTracking::BoxFaces) {
        face_references = {-3, -2, -1, 1, 2, 3};
    }
    for (const auto& feature : features) {
        if (const auto* treatment = std::get_if<EdgeTreatment>(&feature.operation);
            treatment && tracking != StockTracking::AllEdges) {
            for (const auto& edge : treatment->edges) {
                if (const auto* rim = std::get_if<phoxal::cad::StockRim>(&edge)) {
                    rim_references.push_back(rim->side);
                } else {
                    edge_references.push_back(std::get<0>(edge).first);
                }
            }
        } else if (const auto* shell = std::get_if<Shell>(&feature.operation)) {
            face_references.insert(face_references.end(), shell->openings.begin(), shell->openings.end());
        } else if (const auto* hole = std::get_if<Hole>(&feature.operation); hole && hole->depth) {
            face_references.push_back(hole->side);
        }
    }
    const auto base_bounds = bounds;
    phoxal::cad::StockReferences references(shape, base_bounds, tolerance, edge_references,
                                           rim_references, face_references);
    if (tracking == StockTracking::RepeatSources) {
        references.track_repeat_sources(shape);
    }
    std::vector<ParallelBore> holes;
    bool check_stock = !analytic_box;
    for (const auto& feature : features) {
        const char* cue = &feature == &features.back() ? preview : nullptr;
        try {
            if (const auto* hole = std::get_if<Hole>(&feature.operation)) {
                const auto axis = hole_axis(*hole, base_bounds);
                if (hole->depth) {
                    const auto face = references.resolve(hole->side);
                    const BRepClass_FaceClassifier entry(face, axis.Location(), tolerance);
                    require(entry.State() == TopAbs_IN, "Blind hole center must be inside the selected base face");
                }
                build_hole(shape, *hole, axis, bounds, holes, check_stock, base_path != nullptr,
                           references, feature.id);
                continue;
            } else if (const auto* treatment = std::get_if<EdgeTreatment>(&feature.operation)) {
                build_edge_treatment(shape, *treatment, references, cue);
                check_stock = true;
                continue;
            } else if (const auto* repeat = std::get_if<Repeat>(&feature.operation)) {
                const auto& source = features[repeat->source].operation;
                if (const auto* hole = std::get_if<Hole>(&source)) {
                    const auto axis = hole_axis(*hole, base_bounds);
                    place_copies(*repeat, [&](const gp_Trsf& transform) {
                        build_hole(shape, *hole, axis.Transformed(transform), bounds, holes,
                                   check_stock, base_path != nullptr, references);
                    });
                    continue;
                }
                const auto& sweep = std::get<BooleanSweep>(source);
                const auto tool = phoxal::cad::sweep_shape(sweep.sweep, tolerance);
                place_copies(*repeat, [&](const gp_Trsf& transform) {
                    BRepBuilderAPI_Transform copy(tool, transform, true);
                    require(copy.IsDone(), "Could not place the copied feature");
                    apply_boolean_tool(shape, copy.Shape(), sweep.mode, references);
                });
            } else if (const auto* shell = std::get_if<Shell>(&feature.operation)) {
                build_shell(shape, *shell, references);
            } else {
                const auto& sweep = std::get<BooleanSweep>(feature.operation);
                const auto before = cue ? shape : TopoDS_Shape{};
                apply_boolean_tool(shape, phoxal::cad::sweep_shape(sweep.sweep, tolerance),
                                   sweep.mode, references, feature.id);
                if (cue) {
                    const bool added = sweep.mode == BooleanMode::Add;
                    BRepAlgoAPI_Cut change(added ? shape : before, added ? before : shape);
                    require(change.IsDone() && !change.HasErrors() &&
                            TopExp_Explorer(change.Shape(), TopAbs_SOLID).More(),
                            "Could not locate the changed material");
                    tessellate(change.Shape(), cue);
                }
            }
            bounds = cad_bounds(shape);
            holes.clear();
            check_stock = true;
        } catch (const Standard_Failure& error) {
            throw CadFeatureFailure("CAD feature", feature.id, error.GetMessageString());
        } catch (const std::runtime_error& error) {
            throw CadFeatureFailure("CAD feature", feature.id, error.what());
        }
    }
    return {std::move(shape), std::move(references), std::move(id)};
}

void write_step(const TopoDS_Shape& shape, const char* output) {
    STEPControl_Writer writer;
    require(writer.Transfer(shape, STEPControl_AsIs) == IFSelect_RetDone,
            "Could not transfer the evaluated CAD solid to STEP");
    // Evaluated geometry is a derived artifact and must have a repeatable identity.
    for (auto header = writer.Model()->Header(); header.More(); header.Next()) {
        const auto file = Handle(HeaderSection_FileName)::DownCast(header.Value());
        if (!file.IsNull()) {
            file->SetName(new TCollection_HAsciiString("phoxal.step"));
            file->SetTimeStamp(new TCollection_HAsciiString("1970-01-01T00:00:00"));
        }
    }
    require(writer.Write(output) == IFSelect_RetDone, "Could not write evaluated CAD STEP");
}

double length(std::istream& input) {
    double value = 0.;
    require((input >> value) && std::isfinite(value) && value > 0.,
            "Expected a positive finite STEP dimension");
    return value;
}

TopoDS_Shape export_shape(std::istream& input, const fs::path& directory, std::size_t index) {
    std::string kind;
    require(static_cast<bool>(input >> kind), "Missing STEP part geometry");
    if (kind == "step") {
        return read(directory / ("part-" + std::to_string(index) + ".step"));
    }
    if (kind == "box") {
        const auto x = length(input);
        const auto y = length(input);
        const auto z = length(input);
        return BRepPrimAPI_MakeBox(gp_Pnt(-x / 2., -y / 2., -z / 2.), x, y, z).Shape();
    }
    require(kind == "sphere" || kind == "cylinder" || kind == "capsule",
            "Unknown STEP part geometry");
    const auto radius = length(input);
    if (kind == "sphere") {
        return BRepPrimAPI_MakeSphere(radius).Shape();
    }
    const auto height = length(input);
    const auto barrel = kind == "capsule" ? height - 2. * radius : height;
    require(barrel >= 0., "Capsule length is shorter than its diameter");
    if (barrel == 0.) {
        return BRepPrimAPI_MakeSphere(radius).Shape();
    }
    const auto cylinder = centered_cylinder(radius, barrel);
    if (kind == "cylinder") {
        return cylinder;
    }
    const gp_Pnt bottom(0., 0., -barrel / 2.);
    const gp_Pnt top(0., 0., barrel / 2.);
    BRepAlgoAPI_Fuse lower(cylinder, BRepPrimAPI_MakeSphere(bottom, radius).Shape());
    require(lower.IsDone() && !lower.HasErrors(), "Could not join the lower capsule cap");
    BRepAlgoAPI_Fuse capsule(lower.Shape(), BRepPrimAPI_MakeSphere(top, radius).Shape());
    require(capsule.IsDone() && !capsule.HasErrors(), "Could not join the upper capsule cap");
    return capsule.Shape();
}

std::ifstream open_export_manifest(const fs::path& manifest) {
    require(fs::is_regular_file(manifest) && fs::file_size(manifest) <= 128 * 1024,
            "Invalid STEP assembly request");
    std::ifstream input(manifest);
    input.imbue(std::locale::classic());
    return input;
}

struct ExportHeader {
    std::string name;
    std::string mode;
    std::size_t count = 0;
};

ExportHeader read_export_header(std::istream& input) {
    ExportHeader header;
    std::string version;
    require((input >> version >> header.mode >> std::quoted(header.name) >> header.count)
                && version == "step-assembly-v1" && !header.name.empty()
                && header.count > 0 && header.count <= max_export_parts
                && (header.mode == "assembly" || (header.mode == "part" && header.count == 1)),
            "Invalid STEP assembly header");
    return header;
}

struct ExportPart {
    std::string name;
    TopoDS_Shape shape;
    gp_Trsf pose;
};

ExportPart read_export_part(std::istream& input, const fs::path& directory, std::size_t index) {
    ExportPart part;
    require((input >> std::quoted(part.name)) && !part.name.empty(), "Missing STEP part name");
    std::array<double, 12> values{};
    for (auto& value : values) {
        require((input >> value) && std::isfinite(value), "Invalid STEP part placement");
    }
    part.pose = placement(values);
    part.shape = export_shape(input, directory, index);
    if (std::abs(part.pose.ScaleFactor() - 1.) > 1e-12) {
        gp_Trsf scale;
        scale.SetScale(gp_Pnt{}, part.pose.ScaleFactor());
        BRepBuilderAPI_Transform resized(part.shape, scale, true);
        require(resized.IsDone(), "Could not scale a STEP part");
        part.shape = resized.Shape();
    }
    require(!part.shape.IsNull() && BRepCheck_Analyzer(part.shape).IsValid(),
            "Invalid STEP part shape");
    part.pose.SetScaleFactor(1.);
    return part;
}

void finish_export(std::istream& input) {
    std::string trailing;
    require(!(input >> trailing) && input.eof() && !input.bad(), "Unexpected STEP assembly data");
}

TopoDS_Shape reorient(const TopoDS_Shape& shape, const gp_Trsf& pose) {
    BRepBuilderAPI_Transform reoriented(shape, pose, true);
    require(reoriented.IsDone(), "Could not orient the local STEP part");
    return reoriented.Shape();
}

void inspect_pair(const fs::path& manifest, const char* report) {
    auto input = open_export_manifest(manifest);
    const auto header = read_export_header(input);
    require(header.mode == "assembly" && header.count == 2, "Expected two Solid references");
    const auto first = read_export_part(input, manifest.parent_path(), 0);
    const auto second = read_export_part(input, manifest.parent_path(), 1);
    finish_export(input);
    for (const auto* part : {&first, &second}) {
        TopExp_Explorer solids(part->shape, TopAbs_SOLID);
        require(solids.More() && !TopExp_Explorer(part->shape, TopAbs_FACE, TopAbs_SOLID).More(),
                "Each reference must contain closed Solids");
        for (; solids.More(); solids.Next()) {
            require(has_closed_shells(solids.Current()), "Each reference must contain closed Solids");
        }
    }
    const auto fit = separation(reorient(first.shape, first.pose), reorient(second.shape, second.pose));
    std::ofstream output(report);
    output.imbue(std::locale::classic());
    require(output.is_open(), "Could not open the CAD separation report");
    output << std::setprecision(17) << "step-separation-v1 " << fit.distance << ' ' << fit.volume;
    emit(output, fit.first);
    emit(output, fit.second);
    emit(output, fit.centre);
    output << '\n';
    output.flush();
    require(output.good(), "Could not write the CAD separation report");
}

void export_assembly(const fs::path& manifest, const char* output) {
    auto input = open_export_manifest(manifest);
    const auto header = read_export_header(input);
    Handle(TDocStd_Document) document = new TDocStd_Document("BinXCAF");
    const auto tool = XCAFDoc_DocumentTool::ShapeTool(document->Main());
    TDF_Label assembly;
    if (header.mode == "assembly") {
        assembly = tool->NewShape();
        TDataStd_Name::Set(assembly, TCollection_ExtendedString(header.name.c_str(), true));
    }
    for (std::size_t index = 0; index < header.count; ++index) {
        const auto part = read_export_part(input, manifest.parent_path(), index);
        const auto title = TCollection_ExtendedString(part.name.c_str(), true);
        if (assembly.IsNull()) {
            TDataStd_Name::Set(tool->AddShape(reorient(part.shape, part.pose), false), title);
            continue;
        }
        const auto label = tool->AddShape(part.shape, false);
        TDataStd_Name::Set(label, title);
        const auto component = tool->AddComponent(assembly, label, TopLoc_Location(part.pose));
        require(!component.IsNull(), "Could not add a STEP assembly component");
        TDataStd_Name::Set(component, title);
    }
    finish_export(input);
    tool->UpdateAssemblies();
    STEPCAFControl_Writer writer;
    require(writer.Transfer(document, STEPControl_AsIs), "Could not transfer the STEP assembly");
    require(writer.Write(output) == IFSelect_RetDone, "Could not write the STEP assembly");
}

void export_mesh(const fs::path& manifest, const char* output) {
    auto input = open_export_manifest(manifest);
    const auto header = read_export_header(input);
    require(header.mode == "part", "Manufacturing export requires one Solid");
    const auto part = read_export_part(input, manifest.parent_path(), 0);
    finish_export(input);
    const auto solid = single_closed_solid(part.shape);
    require(!solid.IsNull(), "Manufacturing export requires one closed CAD solid");
    tessellate(reorient(solid, part.pose), output);
}

struct PickRequest {
    phoxal::cad::PickRay ray;
    std::string mode;
};

phoxal::cad::PickRay read_pick_ray(std::istream& request) {
    double x{}, y{}, z{}, dx{}, dy{}, dz{}, distance{}, snap{};
    require(bool(request >> x >> y >> z >> dx >> dy >> dz >> distance >> snap) &&
            std::isfinite(x) && std::isfinite(y) && std::isfinite(z) &&
            std::isfinite(dx) && std::isfinite(dy) && std::isfinite(dz) &&
            std::isfinite(distance) && distance > 0. && std::isfinite(snap) && snap >= 0.,
            "Invalid CAD pick ray");
    return {gp_Lin(gp_Pnt(x, y, z), gp_Dir(dx, dy, dz)), distance, snap};
}

PickRequest read_pick_request(const fs::path& parameters) {
    require(fs::is_regular_file(parameters) && fs::file_size(parameters) <= 2048,
            "Invalid CAD pick request");
    std::ifstream request(parameters);
    request.imbue(std::locale::classic());
    std::string version, mode, trailing;
    require(bool(request >> version >> mode) &&
            version == "step-pick-v1" && (mode == "face" || mode == "edge" || mode == "bore" ||
                                         mode == "plane" || mode == "axis" || mode == "vertex"),
            "Invalid CAD pick mode");
    const auto ray = read_pick_ray(request);
    require(!(request >> trailing) && request.eof(), "Invalid CAD pick request");
    return {ray, std::move(mode)};
}

std::ofstream open_pick_report(const char* report) {
    std::ofstream output(report);
    output.imbue(std::locale::classic());
    output << std::setprecision(17);
    require(output.is_open(), "Could not write the CAD pick report");
    return output;
}

void pick_geometry(const fs::path& manifest, const fs::path& parameters, const char* report) {
    auto input = open_export_manifest(manifest);
    const auto header = read_export_header(input);
    require(header.mode == "part", "CAD picking requires one Solid");
    const auto part = read_export_part(input, manifest.parent_path(), 0);
    finish_export(input);

    const auto [ray, mode] = read_pick_request(parameters);
    auto output = open_pick_report(report);
    phoxal::cad::pick(output, reorient(part.shape, part.pose), ray, mode, tolerance);
    require(output.good(), "Could not write the CAD pick report");
}

void write_solid_section(std::ostream& output, const TopoDS_Shape& shape, const gp_Pln& sketch) {
    const auto origin = sketch.Location();
    const auto normal = sketch.Axis().Direction();
    Bnd_Box bounds;
    BRepBndLib::Add(shape, bounds);
    require(!bounds.IsVoid() && !bounds.IsOpen(), "Sketch Intersect requires finite Solid bounds");
    const auto low = bounds.CornerMin();
    const auto high = bounds.CornerMax();
    gp_Pnt center((low.XYZ() + high.XYZ()) / 2.);
    const double radius = low.Distance(high) / 2. + tolerance;
    const double separation = gp_Vec(origin, center).Dot(gp_Vec(normal));
    if (std::abs(separation) <= radius) {
        center.Translate(gp_Vec(normal) * -separation);
        const auto plane = BRepBuilderAPI_MakeFace(gp_Pln(center, normal),
                                                   -radius, radius, -radius, radius).Face();
        BRepAlgoAPI_Common section(shape, plane);
        require(section.IsDone() && !section.HasErrors(), "Could not intersect the Solid with the Sketch plane");
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(section.Shape(), TopAbs_FACE, faces);
        require(faces.Extent() <= 32, "This intersection exceeds the Sketch profile limit");
        for (int i = 1; i <= faces.Extent(); ++i) {
            if (i > 1) {
                output << ',';
            }
            phoxal::cad::pick_face_outline(output, TopoDS::Face(faces(i)));
        }
    }
}

void write_entity_section(std::ostream& output, const TopoDS_Shape& shape, const gp_Pln& sketch,
                          const phoxal::cad::PickRay& ray, const std::string& mode) {
    const auto empty = [&](const char* status) {
        output << "],\"curves\":[],\"points\":[],\"status\":\"" << status << '"';
    };
    IntCurvesFace_ShapeIntersector hits;
    const auto first = phoxal::cad::first_visible_hit(hits, shape, ray, tolerance);
    TopoDS_Shape entity;
    if (mode == "face") {
        if (first == 0 || hits.State(first) != TopAbs_IN ||
            !phoxal::cad::unique_nearest_face(hits, first, tolerance)) {
            return empty("no_target");
        }
        const auto face = hits.Face(first);
        const BRepAdaptor_Surface surface(face);
        if (surface.GetType() == GeomAbs_Plane &&
            surface.Plane().Axis().Direction().IsParallel(sketch.Axis().Direction(), 1e-10) &&
            sketch.Distance(surface.Plane().Location()) <= tolerance) {
            phoxal::cad::pick_face_outline(output, face);
            return empty("ok");
        }
        entity = face;
    } else {
        const auto hit = first == 0 ? std::nullopt :
            phoxal::cad::nearest_edge(hits, first, ray, tolerance);
        if (!hit) {
            return empty("no_target");
        }
        entity = hit->edge;
    }

    BRepAlgoAPI_Section section(entity, sketch);
    require(section.IsDone() && !section.HasErrors(),
            "Could not intersect the selection with the Sketch plane.");
    TopTools_IndexedMapOfShape curves, vertices, endpoints;
    TopExp::MapShapes(section.Shape(), TopAbs_EDGE, curves);
    TopExp::MapShapes(section.Shape(), TopAbs_VERTEX, vertices);
    require(curves.Extent() <= 64 && vertices.Extent() <= 128,
            "The intersection contains too many Sketch entities.");
    std::ostringstream segments;
    segments.imbue(std::locale::classic());
    segments << std::setprecision(17);
    int count = 0;
    for (int i = 1; i <= curves.Extent(); ++i) {
        const auto edge = TopoDS::Edge(curves(i));
        if (!phoxal::cad::write_planar_edge(segments, edge, count)) {
            return empty("unsupported_curve");
        }
        TopExp::MapShapes(edge, TopAbs_VERTEX, endpoints);
    }
    output << "],\"curves\":[" << segments.str() << "],\"points\":[";
    bool separate = false;
    for (int i = 1; i <= vertices.Extent(); ++i) {
        if (!endpoints.Contains(vertices(i))) {
            if (separate) output << ',';
            phoxal::cad::pick_point(output, BRep_Tool::Pnt(TopoDS::Vertex(vertices(i))));
            separate = true;
        }
    }
    output << "],\"status\":\"ok\"";
}

void sketch_section(const fs::path& manifest, const fs::path& parameters, const char* report) {
    auto input = open_export_manifest(manifest);
    const auto header = read_export_header(input);
    require(header.mode == "part", "Sketch Intersect requires one Solid");
    const auto part = read_export_part(input, manifest.parent_path(), 0);
    finish_export(input);
    const auto shape = reorient(part.shape, part.pose);

    require(fs::is_regular_file(parameters) && fs::file_size(parameters) <= 1024,
            "Invalid Sketch Intersect request");
    std::ifstream request(parameters);
    request.imbue(std::locale::classic());
    std::string version, mode, trailing;
    double x{}, y{}, z{}, nx{}, ny{}, nz{};
    require(bool(request >> version >> mode >> x >> y >> z >> nx >> ny >> nz) &&
            version == "sketch-section-v2" && (mode == "solid" || mode == "face" || mode == "edge") &&
            std::isfinite(x) && std::isfinite(y) && std::isfinite(z) &&
            std::isfinite(nx) && std::isfinite(ny) && std::isfinite(nz), "Invalid Sketch plane");
    const auto ray = read_pick_ray(request);
    require(!(request >> trailing) && request.eof(), "Invalid Sketch Intersect request");

    const gp_Pln sketch(gp_Pnt(x, y, z), gp_Dir(nx, ny, nz));
    auto output = open_pick_report(report);
    output << "{\"version\":2,\"profiles\":[";
    if (mode == "solid") {
        write_solid_section(output, shape, sketch);
        output << "],\"curves\":[],\"points\":[],\"status\":\"ok\"";
    } else {
        write_entity_section(output, shape, sketch, ray, mode);
    }
    output << "}\n";
    require(output.good(), "Could not write the Sketch Intersect report");
}

void pick_stock_edge(const char* model, const fs::path& parameters, const char* report,
                     const char* base_path) {
    const auto [ray, mode] = read_pick_request(parameters);
    require(mode == "edge", "Stock edge picking requires an edge ray");
    const auto evaluated = build_cad(model, base_path, StockTracking::AllEdges);
    auto output = open_pick_report(report);
    phoxal::cad::pick_stock_edge(output, evaluated.shape, evaluated.references, ray, tolerance);
    require(output.good(), "Could not write the CAD pick report");
}

void pick_stock_face(const char* model, const fs::path& parameters, const char* report,
                     const char* base_path) {
    const auto [ray, mode] = read_pick_request(parameters);
    require(mode == "plane", "Stock face picking requires a planar face ray");
    const auto evaluated = build_cad(model, base_path, StockTracking::AllFaces);
    auto output = open_pick_report(report);
    phoxal::cad::pick_stock_face(output, evaluated.shape, evaluated.references,
                                evaluated.base_feature, ray, tolerance);
    require(output.good(), "Could not write the CAD pick report");
}

void pick_repeat_source(const char* model, const fs::path& parameters, const char* report,
                        const char* base_path) {
    const auto [ray, mode] = read_pick_request(parameters);
    require(mode == "face", "Feature picking requires a surface ray");
    const auto evaluated = build_cad(model, base_path, StockTracking::RepeatSources);
    const auto& sources = evaluated.references.repeat_sources();
    const int owner = phoxal::cad::repeat_source(evaluated.shape, sources, ray, tolerance);
    auto output = open_pick_report(report);
    output << "{\"version\":1,\"feature\":";
    if (owner > 0) {
        const auto& feature = sources.name(owner);
        require(stock_feature_id(feature), "Invalid repetition source feature ID");
        output << '"' << feature << '"';
    } else {
        output << "null";
    }
    output << "}\n";
    require(output.good(), "Could not write the CAD feature pick report");
}

void resolve_stock_edge(const char* model, const fs::path& parameters, const char* report,
                        const char* base_path) {
    require(fs::is_regular_file(parameters) && fs::file_size(parameters) <= 256,
            "Invalid CAD stock edge request");
    std::ifstream request(parameters);
    request.imbue(std::locale::classic());
    std::string version, first, second, trailing;
    require(bool(request >> version >> first), "Invalid CAD stock edge reference");
    if (version == "stock-rim-v1") {
        require(!(request >> trailing) && request.eof(), "Invalid CAD stock rim reference");
        const auto evaluated = build_cad(model, base_path, StockTracking::AllEdges);
        const auto rim = evaluated.references.resolve_rim(phoxal::cad::side(first));
        const BRepAdaptor_Curve curve(rim);
        const auto start = curve.FirstParameter();
        auto output = open_pick_report(report);
        output << '[';
        phoxal::cad::pick_point(output, curve.Value(start));
        output << ',';
        phoxal::cad::pick_point(output, curve.Value(start + (curve.LastParameter() - start) / 24.));
        output << "]\n";
        require(output.good(), "Could not write the CAD stock rim report");
        return;
    }
    int positioned{};
    double at{};
    require(bool(request >> second >> positioned >> at) &&
            version == "stock-edge-v1" && (positioned == 0 || positioned == 1) &&
            std::isfinite(at) && std::abs(at) <= 1000. &&
            !(request >> trailing) && request.eof(), "Invalid CAD stock edge reference");
    phoxal::cad::Planes planes{phoxal::cad::side(first), phoxal::cad::side(second)};
    require(phoxal::cad::axis(planes[0]) != phoxal::cad::axis(planes[1]),
            "Choose two distinct CAD stock planes");
    if (phoxal::cad::axis(planes[0]) > phoxal::cad::axis(planes[1])) {
        std::swap(planes[0], planes[1]);
    }
    const auto evaluated = build_cad(model, base_path, StockTracking::AllEdges);
    const auto edge = evaluated.references.resolve(
        planes, positioned == 1 ? std::optional<double>{at * 1000.} : std::nullopt);
    const BRepAdaptor_Curve curve(edge);
    auto output = open_pick_report(report);
    output << '[';
    phoxal::cad::pick_point(output, curve.Value(curve.FirstParameter()));
    output << ',';
    phoxal::cad::pick_point(output, curve.Value(curve.LastParameter()));
    output << "]\n";
    require(output.good(), "Could not write the CAD stock edge report");
}

struct StockAnchorRequest {
    int side;
    std::array<double, 2> tangent_m;
};

const char* anchor_reason(phoxal::cad::AnchorMiss miss) {
    using phoxal::cad::AnchorMiss;
    switch (miss) {
    case AnchorMiss::MissingFace: return "missing_face";
    case AnchorMiss::SplitFace: return "split_face";
    case AnchorMiss::OutsideTrim: return "outside_trim";
    case AnchorMiss::Boundary: return "boundary";
    }
    throw std::runtime_error("Invalid CAD stock anchor result");
}

void resolve_stock_anchors(const char* model, const fs::path& parameters, const char* report) {
    constexpr std::size_t max_anchors = 128;
    require(fs::is_regular_file(parameters) && fs::file_size(parameters) <= 16384,
            "Invalid CAD stock anchor request");
    std::ifstream request(parameters);
    request.imbue(std::locale::classic());
    std::string version, base;
    std::size_t count{};
    require(bool(request >> version >> base >> count) && version == "stock-anchors-v1" &&
            stock_feature_id(base) && count > 0 && count <= max_anchors,
            "Invalid CAD stock anchor header");
    std::vector<StockAnchorRequest> anchors;
    anchors.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        std::string side;
        double u{}, v{};
        require(bool(request >> side >> u >> v) && std::isfinite(u) && std::isfinite(v) &&
                std::abs(u) <= 1000. && std::abs(v) <= 1000., "Invalid CAD stock anchor");
        anchors.push_back({phoxal::cad::side(side), {u, v}});
    }
    std::string trailing;
    require(!(request >> trailing) && request.eof() && !request.bad(),
            "Unexpected CAD stock anchor data");

    const auto evaluated = build_cad(model, nullptr, StockTracking::BoxFaces);
    auto output = open_pick_report(report);
    output << "{\"version\":1,\"base_feature\":\"" << evaluated.base_feature << "\",\"anchors\":[";
    for (std::size_t index = 0; index < anchors.size(); ++index) {
        const auto& [side, tangent] = anchors[index];
        if (index > 0) {
            output << ',';
        }
        output << "{\"side\":\"" << phoxal::cad::side_name(side) << "\",\"tangent_m\":["
               << tangent[0] << ',' << tangent[1] << "],\"point_m\":";
        if (evaluated.base_feature != base) {
            output << "null,\"reason\":\"wrong_base\"}";
            continue;
        }
        const auto result = evaluated.references.anchor(side, {tangent[0] * 1000., tangent[1] * 1000.});
        if (const auto* point = std::get_if<gp_Pnt>(&result)) {
            phoxal::cad::pick_point(output, *point);
            output << ",\"reason\":null}";
        } else {
            output << "null,\"reason\":\"" << anchor_reason(std::get<phoxal::cad::AnchorMiss>(result))
                   << "\"}";
        }
    }
    output << "]}\n";
    require(output.good(), "Could not write the CAD stock anchor report");
}
} // namespace

int main(int argc, char** argv) {
    try {
        if (argc >= 3 && std::string(argv[1]) == "--inspect") {
            inspect(argc, argv);
        } else if (argc == 6 && std::string(argv[1]) == "--prepare-import") {
            prepare_import(argv[2], argv[3], argv[4], argv[5]);
        } else if (argc == 4 && std::string(argv[1]) == "--separation") {
            inspect_pair(argv[2], argv[3]);
        } else if (argc == 4 && std::string(argv[1]) == "--export-assembly") {
            export_assembly(argv[2], argv[3]);
        } else if (argc == 4 && std::string(argv[1]) == "--export-mesh") {
            export_mesh(argv[2], argv[3]);
        } else if (argc == 5 && std::string(argv[1]) == "--pick") {
            pick_geometry(argv[2], argv[3], argv[4]);
        } else if (argc == 5 && std::string(argv[1]) == "--sketch-section") {
            sketch_section(argv[2], argv[3], argv[4]);
        } else if ((argc == 5 || argc == 6) && std::string(argv[1]) == "--pick-stock-edge") {
            pick_stock_edge(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : nullptr);
        } else if ((argc == 5 || argc == 6) && std::string(argv[1]) == "--pick-stock-face") {
            pick_stock_face(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : nullptr);
        } else if ((argc == 5 || argc == 6) && std::string(argv[1]) == "--pick-repeat-source") {
            pick_repeat_source(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : nullptr);
        } else if ((argc == 5 || argc == 6) && std::string(argv[1]) == "--resolve-stock-edge") {
            resolve_stock_edge(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : nullptr);
        } else if (argc == 5 && std::string(argv[1]) == "--resolve-stock-anchors") {
            resolve_stock_anchors(argv[2], argv[3], argv[4]);
        } else if (((argc == 6 || argc == 7) && std::string(argv[1]) == "--evaluate") ||
                   ((argc == 7 || argc == 8) && std::string(argv[1]) == "--evaluate-preview")) {
            const bool preview = std::string(argv[1]) == "--evaluate-preview";
            const int base = preview ? 7 : 6;
            const auto evaluated = [&] {
                try {
                    return build_cad(argv[2], argc > base ? argv[base] : nullptr,
                                     StockTracking::Features, preview ? argv[6] : nullptr);
                } catch (const CadFeatureFailure& error) {
                    if (stock_feature_id(error.id)) {
                        std::ofstream report(std::string(argv[4]) + ".failure");
                        report << "cad-failure-v1 " << error.id << '\n';
                    }
                    throw;
                }
            }();
            const auto& shape = evaluated.shape;
            write_mass(shape, argv[4]);
            tessellate(shape, argv[3], true);
            write_step(shape, argv[5]);
        } else {
            require(argc == 5 && std::string(argv[1]) == "--prepare",
                    "Expected --prepare with a frozen STEP input and mesh and mass output paths");
            const auto shape = read(argv[2]);
            write_mass(shape, argv[4]);
            tessellate(shape, argv[3], true);
        }
        return 0;
    } catch (const Standard_Failure& error) {
        std::cerr << "Open Cascade could not prepare STEP geometry: " << error.GetMessageString() << '\n';
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
    }
    return 1;
}
